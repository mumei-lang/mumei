use super::fragment::*;
use super::module_env::*;
use super::nlae_reporter::*;
use super::profiler::{ObligationCost, UnmeasuredObligation};
use super::support::*;
use super::translator::*;
use super::types::*;
use super::*;
use crate::reconstruction_loss::ReconstructionLoss;
use crate::structured_feedback::{
    classify_outcome, OutcomeClass, OutcomeEvidence, StructuredFeedback,
};
use crate::verification::invariant_inference::InferredInvariant;
use regex::Regex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone)]
pub struct SolverRuntimeRecord {
    pub base_ms: u64,
    pub multiplier: u64,
    pub effective_ms: u64,
    pub string_constraints: bool,
    pub array_forall: bool,
}

thread_local! {
    static SOLVER_RUNTIME_RECORDS: std::cell::RefCell<std::collections::HashMap<String, SolverRuntimeRecord>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static VISUALIZER_REPORT_CAPTURE: std::cell::RefCell<Option<Option<serde_json::Value>>> =
        const { std::cell::RefCell::new(None) };
}

/// Returns the last visualizer report written by this operation, without rereading it from disk.
pub fn with_visualizer_report_capture<T>(
    enabled: bool,
    run: impl FnOnce() -> T,
) -> (T, Option<serde_json::Value>) {
    if !enabled {
        return (run(), None);
    }
    struct Restore(Option<Option<serde_json::Value>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            VISUALIZER_REPORT_CAPTURE.replace(self.0.take());
        }
    }
    let _restore = Restore(VISUALIZER_REPORT_CAPTURE.replace(Some(None)));
    let result = run();
    (result, VISUALIZER_REPORT_CAPTURE.replace(None).flatten())
}

fn record_solver_runtime(atom_name: &str, record: SolverRuntimeRecord) {
    SOLVER_RUNTIME_RECORDS.with(|records| {
        records.borrow_mut().insert(atom_name.to_string(), record);
    });
}

pub fn take_solver_runtime(atom_name: &str) -> Option<SolverRuntimeRecord> {
    SOLVER_RUNTIME_RECORDS.with(|records| records.borrow_mut().remove(atom_name))
}

fn clause_label_for<'a>(
    atom: &'a crate::parser::Atom,
    kind: crate::parser::ClauseKind,
    conjunct: &str,
) -> Option<&'a str> {
    atom.clause_labels
        .iter()
        .find(|label| {
            let conjunct = conjunct.trim();
            label.kind == kind
                && (crate::verification::spec_validation::strip_wrapping_parens(&label.clause)
                    == conjunct
                    || split_top_level_conjunctions(&label.clause)
                        .iter()
                        .any(|part| part.trim() == conjunct))
        })
        .map(|label| label.label.as_str())
}

fn body_identifier_names(body: &str) -> Vec<String> {
    let mut names = body
        .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
        .filter(|name| {
            name.chars()
                .next()
                .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        })
        .map(str::to_string)
        .collect::<HashSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    names.sort();
    names
}

pub fn clause_label_for_atom<'a>(
    atom: &'a crate::parser::Atom,
    kind: crate::parser::ClauseKind,
    conjunct: &str,
) -> Option<&'a str> {
    clause_label_for(atom, kind, conjunct)
}

pub fn unchecked_trusted_cover_warning(atom: &crate::parser::Atom) -> Option<String> {
    (atom.trust_level == TrustLevel::Trusted && !atom.covers.is_empty()).then(|| {
        format!(
            "warning: cover clauses in trusted atom `{}` were not checked because body verification is skipped",
            atom.name
        )
    })
}

pub fn write_body_skip_report(
    atom: &crate::parser::Atom,
    output_dir: &Path,
    diagnostics: &[String],
) -> bool {
    let (status, reason) = match atom.trust_level {
        TrustLevel::Trusted => (
            "trusted",
            "Trusted: body verification skipped, contract assumed correct.",
        ),
        TrustLevel::Unverified => {
            eprintln!(
                "  ⚠️  Warning: atom '{}' is marked as 'unverified'. \
                       Verification results may be incomplete.",
                atom.name
            );
            if atom.ensures.trim() != "true"
                || atom.requires.trim() != "true"
                || !atom.covers.is_empty()
            {
                return false;
            }
            ("unverified", "Unverified: no contract to verify.")
        }
        TrustLevel::Verified => return false,
    };
    let mut diagnostics = diagnostics.to_vec();
    diagnostics.extend(unchecked_trusted_cover_warning(atom));
    save_visualizer_report(
        output_dir,
        status,
        &atom.name,
        "N/A",
        "N/A",
        reason,
        None,
        "",
        None,
        Some(&atom.span),
        None,
        None,
        None,
        Some(&diagnostics),
        None,
    );
    true
}

/// mumei.toml の [proof]/[build] 設定を反映した verify
/// timeout_ms: Z3 ソルバのタイムアウト（ミリ秒）
/// global_max_unroll: BMC のグローバル展開深度
///
/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn verify_with_config(
    hir_atom: &HirAtom,
    output_dir: &Path,
    module_env: &ModuleEnv,
    timeout_ms: u64,
    global_max_unroll: usize,
) -> MumeiResult<Vec<InferredInvariant>> {
    verify_inner(
        hir_atom,
        output_dir,
        module_env,
        VerifyInnerOptions {
            timeout_ms,
            global_max_unroll,
            enable_spurious_detection: true,
            enable_vacuity_check: false,
            ieee754_f64: false,
            bitvec_i64: false,
            check_i64_overflow: false,
            property_based_config: None,
            ignore_ambient_verification_timeout: false,
            task_id: orchestration_task_id_from_env(),
            generation_id: orchestration_generation_id_from_env(),
        },
    )
    .map(|(inferred_invariants, _, _)| inferred_invariants)
}

/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn verify_with_verification_config(
    hir_atom: &HirAtom,
    output_dir: &Path,
    module_env: &ModuleEnv,
    config: &VerificationConfig,
) -> MumeiResult<(
    Vec<InferredInvariant>,
    Vec<serde_json::Value>,
    VerificationAssuranceMetadata,
)> {
    verify_inner(
        hir_atom,
        output_dir,
        module_env,
        VerifyInnerOptions {
            timeout_ms: config.timeout_ms,
            global_max_unroll: config.global_max_unroll,
            enable_spurious_detection: config.enable_spurious_detection,
            enable_vacuity_check: config.enable_vacuity_check,
            ieee754_f64: config.ieee754_f64,
            bitvec_i64: config.bitvec_i64,
            check_i64_overflow: config.check_i64_overflow,
            property_based_config: config.property_based_test.as_ref(),
            ignore_ambient_verification_timeout: config.ignore_ambient_verification_timeout,
            task_id: orchestration_task_id_from_env(),
            generation_id: orchestration_generation_id_from_env(),
        },
    )
}

/// Runs on the caller's thread; recursive lowering depth is bounded by the caller's stack.
/// The `mumei` CLI runs verification on a 256 MiB worker (`MUMEI_WORKER_STACK_SIZE`).
pub fn verify_module(
    module_env: &ModuleEnv,
    config: &VerificationConfig,
) -> MumeiResult<ModuleVerificationReport> {
    let cross_spec = if config.enable_cross_spec_verification {
        Some(CrossSpecVerifier::new(module_env).verify_all())
    } else {
        None
    };
    let decidable_fragment = if config.collect_decidable_fragment_metrics {
        Some(collect_decidable_fragment_metrics(module_env))
    } else {
        None
    };

    Ok(ModuleVerificationReport {
        cross_spec,
        decidable_fragment,
        loss_vector: None,
    })
}

pub fn verify(hir_atom: &HirAtom, output_dir: &Path, module_env: &ModuleEnv) -> MumeiResult<()> {
    verify_inner(
        hir_atom,
        output_dir,
        module_env,
        VerifyInnerOptions {
            timeout_ms: 10000,
            global_max_unroll: BMC_DEFAULT_UNROLL_DEPTH,
            enable_spurious_detection: true,
            enable_vacuity_check: false,
            ieee754_f64: false,
            bitvec_i64: false,
            check_i64_overflow: false,
            property_based_config: None,
            ignore_ambient_verification_timeout: false,
            task_id: orchestration_task_id_from_env(),
            generation_id: orchestration_generation_id_from_env(),
        },
    )
    .map(|_| ())
}

#[derive(Clone)]
pub(crate) struct VerifyInnerOptions<'a> {
    timeout_ms: u64,
    global_max_unroll: usize,
    enable_spurious_detection: bool,
    enable_vacuity_check: bool,
    ieee754_f64: bool,
    bitvec_i64: bool,
    check_i64_overflow: bool,
    property_based_config: Option<&'a PropertyBasedTestConfig>,
    ignore_ambient_verification_timeout: bool,
    task_id: Option<String>,
    generation_id: Option<String>,
}

impl<'a> VerifyInnerOptions<'a> {
    pub(crate) fn for_vacuity(timeout_ms: u64) -> Self {
        Self {
            timeout_ms,
            global_max_unroll: BMC_DEFAULT_UNROLL_DEPTH,
            enable_spurious_detection: true,
            enable_vacuity_check: false,
            ieee754_f64: false,
            bitvec_i64: false,
            check_i64_overflow: false,
            property_based_config: None,
            ignore_ambient_verification_timeout: false,
            task_id: orchestration_task_id_from_env(),
            generation_id: orchestration_generation_id_from_env(),
        }
    }
}

pub const DEFAULT_SELF_CORRECTION_REQUIRED_SUCCESSES: usize = 3;
pub const DEFAULT_SELF_CORRECTION_MAX_REPAIRS: usize = 10;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvergenceIteration {
    pub verification_result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconstruction_loss: Option<ReconstructionLoss>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConvergenceDecision {
    pub converged: bool,
    pub should_stop: bool,
    pub consecutive_successes: usize,
    pub repair_attempts: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
}

pub fn check_convergence(
    history: &[ConvergenceIteration],
    required_successes: usize,
    max_repairs: usize,
    token_cost: u64,
    max_token_cost: Option<u64>,
) -> ConvergenceDecision {
    let required_successes = required_successes.max(1);
    let mut consecutive_successes = 0usize;
    for item in history.iter().rev() {
        let proof_success = matches!(item.verification_result.as_str(), "unsat" | "lean_verified");
        let zero_loss = item
            .reconstruction_loss
            .as_ref()
            .is_none_or(ReconstructionLoss::is_zero_loss);
        if proof_success && zero_loss {
            consecutive_successes += 1;
        } else {
            break;
        }
    }

    let repair_attempts = history
        .iter()
        .filter(|item| {
            !matches!(item.verification_result.as_str(), "unsat" | "lean_verified")
                || item
                    .reconstruction_loss
                    .as_ref()
                    .is_some_and(|loss| !loss.is_zero_loss())
        })
        .count();
    let converged = consecutive_successes >= required_successes;
    let token_exceeded = max_token_cost.is_some_and(|limit| token_cost > limit);
    let max_repairs_exhausted = repair_attempts >= max_repairs;
    let stop_reason = if converged {
        Some("converged".to_string())
    } else if max_repairs_exhausted {
        Some("max_repairs_exhausted".to_string())
    } else if token_exceeded {
        Some("token_cost_exceeded".to_string())
    } else {
        None
    };

    ConvergenceDecision {
        converged,
        should_stop: stop_reason.is_some(),
        consecutive_successes,
        repair_attempts,
        stop_reason,
    }
}

fn property_based_help(result: PropertyBasedTestResult) -> Option<String> {
    match result.status.as_str() {
        "failed" => Some(format!(
            "Z3 returned unknown; property-based validation found a counterexample after {} input(s): {:?}",
            result.tests_run, result.shrunk_counterexample
        )),
        "passed" => Some(format!(
            "Z3 returned unknown; property-based validation passed {} generated input(s) as an executable sanity check.",
            result.tests_run
        )),
        _ => None,
    }
}

/// Compile-time metrics for a single atom verification.
/// Tracks the duration of each phase and total constraint count.
pub struct VerificationMetrics {
    pub atom_name: String,
    pub phase_times: Vec<(String, std::time::Duration)>,
    pub total_constraints: usize,
    pub z3_check_time: std::time::Duration,
    pub solver_config_fingerprint: String,
    pub task_id: Option<String>,
    pub timeout_ms: u64,
    pub cancel_reason: Option<String>,
}

impl VerificationMetrics {
    pub(crate) fn new(atom_name: &str) -> Self {
        Self {
            atom_name: atom_name.to_string(),
            phase_times: Vec::new(),
            total_constraints: 0,
            z3_check_time: std::time::Duration::ZERO,
            solver_config_fingerprint: String::new(),
            task_id: None,
            timeout_ms: 0,
            cancel_reason: orchestration_cancel_reason_from_env(),
        }
    }

    pub(crate) fn record_phase(&mut self, name: &str, duration: std::time::Duration) {
        self.phase_times.push((name.to_string(), duration));
        super::phase_artifacts::complete_phase(name);
    }

    /// Print metrics to stderr only when explicitly requested for debugging.
    pub fn print_summary(&self) {
        let enabled = std::env::var("MUMEI_ENABLE_VERIFICATION_METRICS")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        if !enabled {
            return;
        }
        eprintln!("  [metrics] atom '{}' verification phases:", self.atom_name);
        for (name, dur) in &self.phase_times {
            eprintln!("    {}: {:.3}ms", name, dur.as_secs_f64() * 1000.0);
        }
        eprintln!(
            "    total_constraints: {}, z3_check: {:.3}ms",
            self.total_constraints,
            self.z3_check_time.as_secs_f64() * 1000.0
        );
        if !self.solver_config_fingerprint.is_empty() {
            eprintln!(
                "    task_id: {:?}, timeout_ms: {}, solver_config_fingerprint: {}",
                self.task_id, self.timeout_ms, self.solver_config_fingerprint
            );
        }
        if let Some(cancel_reason) = &self.cancel_reason {
            eprintln!("    cancel_reason: {}", cancel_reason);
        }
    }
}

fn orchestration_task_id_from_env() -> Option<String> {
    std::env::var("MUMEI_TASK_ID")
        .ok()
        .filter(|value| !value.is_empty())
}

fn orchestration_generation_id_from_env() -> Option<String> {
    std::env::var("MUMEI_GENERATION_ID")
        .ok()
        .filter(|value| !value.is_empty())
}

fn orchestration_cancel_reason_from_env() -> Option<String> {
    std::env::var("MUMEI_CANCEL_REASON")
        .ok()
        .filter(|value| !value.is_empty())
}

fn orchestration_timeout_ms_from_env() -> Option<u64> {
    std::env::var("MUMEI_VERIFICATION_TIMEOUT_MS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
}

fn orchestration_solver_config_fingerprint_from_env() -> Option<String> {
    std::env::var("MUMEI_SOLVER_CONFIG_FINGERPRINT")
        .ok()
        .filter(|value| !value.is_empty())
}

pub fn compute_solver_config_fingerprint(
    timeout_ms: u64,
    mbqi_enabled: bool,
    has_string_constraints: bool,
    has_array_forall: bool,
    enable_spurious_detection: bool,
) -> String {
    let payload = format!(
        "z3.timeout_ms={};smt.mbqi={};string_constraints={};array_forall={};spurious_detection={}",
        timeout_ms,
        mbqi_enabled,
        has_string_constraints,
        has_array_forall,
        enable_spurious_detection
    );
    let mut hasher = Sha256::new();
    hasher.update(payload.as_bytes());
    hex::encode(hasher.finalize())
}

/// PR 1: Centralised Z3 solver tuning for atoms whose contracts mix
/// `forall(i, …, arr[i] …)` quantifiers with `Array::store` updates.
///
/// We enable model-based quantifier instantiation (`smt.mbqi`) on the
/// solver so that `forall(i, …, arr[i] …)` pattern triggers fire under
/// post-store array states. `mbqi` is a module-level (`smt.*`) param so
/// it must be set on the solver via `Params`, not on `Config` (which
/// only accepts global Z3 parameters).
///
/// We deliberately do NOT also tune `qi.eager_threshold` here:
/// empirically, the z3-rs binding (0.12) silently drops the surrounding
/// solver assertions when an unrecognized solver param is set, which
/// would erase the requires-side forall and make every quantified
/// ensures fail. `mbqi` alone is enough to recover post-store ensures
/// verification on top of the pattern extraction performed by
/// `expr_to_z3` / `stmt_to_z3`.
///
/// Centralising this in a helper keeps the verifier's main z3 setup
/// focused on the verification body and gives future tuning passes a
/// single place to extend (e.g. per-atom `forall+store` heuristics).
pub(crate) fn configure_array_quantifier_params(ctx: &Context, solver: &Solver) {
    let mut params = z3::Params::new(ctx);
    params.set_bool("mbqi", true);
    solver.set_params(&params);
}

/// P10-D / C-2: nlsat-first tuning for bounded low-degree nonlinear atoms
/// (see `fragment::bounded_low_degree_nonlinear_profile`).
///
/// The smt arithmetic solver only falls back to the bounded `nlsat` check
/// after `arith.nl.delay` (default 10 in Z3 4.14) final-check rounds of incremental
/// linearization. For obligations we already know are small polynomials over
/// bounded variables we invoke `nlsat` immediately and keep Groebner-basis
/// lemmas enabled, so Z3 decides `sat`/`unsat` inside the normal timeout and
/// only a genuine `unknown`/timeout demotes the atom to Lean. All names are
/// recognized `smt.arith.nl.*` module parameters (unrecognized solver params
/// would silently drop assertions in z3-rs 0.12, see
/// `configure_array_quantifier_params`).
/// Spec-validation solvers for bounded nonlinear atoms use these parameters too.
pub(crate) fn configure_nlsat_first_params(ctx: &Context, solver: &Solver) {
    let mut params = z3::Params::new(ctx);
    params.set_bool("arith.nl", true);
    params.set_bool("arith.nl.nra", true);
    params.set_bool("arith.nl.grobner", true);
    params.set_u32("arith.nl.delay", 0);
    solver.set_params(&params);
}

/// Human-readable demotion notice for an nlsat-first atom whose Z3 check ended
/// `unknown`. The wording keeps the existing `z3_result_from_error_message`
/// classes: a solver timeout/cancel maps to `timeout` (→ `z3_timeout`),
/// anything else to `unknown` (→ `nonlinear_arithmetic`).
pub(crate) fn nlsat_first_unknown_message(solver: &Solver, phase: &str) -> String {
    let reason = solver.get_reason_unknown().unwrap_or_default();
    let lowered = reason.to_ascii_lowercase();
    if lowered.contains("timeout") || lowered.contains("canceled") || lowered.contains("cancelled")
    {
        format!(
            "Z3 nlsat timeout {phase} (bounded low-degree nonlinear arithmetic tried with nlsat first; demoted to Lean escalation, reason: {reason})."
        )
    } else {
        format!(
            "Z3 returned unknown {phase} (bounded low-degree nonlinear arithmetic tried with nlsat first; demoted to Lean escalation{}).",
            if reason.is_empty() {
                String::new()
            } else {
                format!(", reason: {reason}")
            }
        )
    }
}

pub(crate) fn append_unknown_fallback_note(
    message: String,
    retry_result: Option<SatResult>,
) -> String {
    if retry_result == Some(SatResult::Unknown) {
        format!(
            "{}; bounded smt tactic retry also returned unknown.",
            message.trim_end_matches('.')
        )
    } else {
        message
    }
}

enum ClauseLoweringOutcome<'a> {
    Trivial,
    Skipped,
    Lowered(Bool<'a>),
}

/// Check every pending termination obligation against the atom's solver,
/// which now carries the preconditions. On Sat/Unknown the measure is not
/// guaranteed to decrease: save the failure report and return the error.
#[allow(clippy::too_many_arguments)]
fn drain_pending_termination<'a>(
    vc: &VCtx<'a>,
    solver: &Solver<'a>,
    atom: &Atom,
    module_env: &ModuleEnv,
    env: &Env<'a>,
    output_dir: &Path,
    diagnostics: &[String],
) -> MumeiResult<()> {
    let pending: Vec<(Bool<'a>, String)> = vc
        .recursion
        .pending_termination
        .borrow_mut()
        .drain(..)
        .collect();
    for (obligation, callee_name) in &pending {
        solver.push();
        solver.assert(&obligation.not());
        let check = super::resource_limit::check(solver);
        let err = match check {
            SatResult::Sat => Some(termination_violation_error(
                vc,
                solver,
                env,
                callee_name,
                VerdictKind::Rejected,
            )),
            SatResult::Unknown => Some(termination_violation_error(
                vc,
                solver,
                env,
                callee_name,
                VerdictKind::Inconclusive,
            )),
            SatResult::Unsat => None,
        };
        solver.pop(1);
        if let Some(err) = err {
            let err_str = format!("{}", err);
            let counterexample = counterexample_from_error(&err);
            let constraint_mappings = build_constraint_mappings_for_atom(atom, module_env);
            let semantic_fb = build_semantic_feedback(
                &constraint_mappings,
                counterexample.as_ref(),
                atom,
                FAILURE_TERMINATION_MEASURE_VIOLATED,
                None,
            );
            save_visualizer_report(
                output_dir,
                "failed",
                &atom.name,
                "N/A",
                "N/A",
                &err_str,
                counterexample.as_ref(),
                FAILURE_TERMINATION_MEASURE_VIOLATED,
                semantic_fb.as_ref(),
                Some(&atom.span),
                Some(&constraint_mappings),
                None,
                None,
                Some(diagnostics),
                None,
            );
            return Err(err);
        }
    }
    Ok(())
}

fn counterexample_from_error(err: &MumeiError) -> Option<serde_json::Value> {
    if let MumeiError::VerificationError {
        counterexample: Some(ce),
        ..
    } = err
    {
        Some(ce.clone())
    } else {
        None
    }
}

/// Save the termination failure report for errors raised while lowering
/// clauses (which `?` out of `lower_clause_with_skip` with no report) then
/// return the error unchanged.
fn report_termination_error(
    err: MumeiError,
    atom: &Atom,
    module_env: &ModuleEnv,
    output_dir: &Path,
    diagnostics: &[String],
) -> MumeiError {
    let err_str = format!("{}", err);
    if !err_str.contains("Termination measure violation") {
        return err;
    }
    let counterexample = counterexample_from_error(&err);
    let constraint_mappings = build_constraint_mappings_for_atom(atom, module_env);
    let semantic_fb = build_semantic_feedback(
        &constraint_mappings,
        counterexample.as_ref(),
        atom,
        FAILURE_TERMINATION_MEASURE_VIOLATED,
        None,
    );
    save_visualizer_report(
        output_dir,
        "failed",
        &atom.name,
        "N/A",
        "N/A",
        &err_str,
        counterexample.as_ref(),
        FAILURE_TERMINATION_MEASURE_VIOLATED,
        semantic_fb.as_ref(),
        Some(&atom.span),
        Some(&constraint_mappings),
        None,
        None,
        Some(diagnostics),
        None,
    );
    err
}

fn normalize_foreign_boolean_literals(clause: &str) -> String {
    lazy_static::lazy_static! {
        static ref TRUE_RE: Regex = Regex::new(r"\bTrue\b").unwrap();
        static ref FALSE_RE: Regex = Regex::new(r"\bFalse\b").unwrap();
    }
    let normalized = TRUE_RE.replace_all(clause, "true");
    FALSE_RE.replace_all(&normalized, "false").into_owned()
}

fn is_literal_true(mut clause: &str) -> bool {
    loop {
        let trimmed = clause.trim();
        if matches!(trimmed, "true" | "True") {
            return true;
        }
        let unwrapped = super::spec_validation::strip_wrapping_parens(trimmed);
        if unwrapped == trimmed {
            return false;
        }
        clause = unwrapped;
    }
}

fn lower_clause_with_skip<'a>(
    vc: &VCtx<'a>,
    env: &mut Env<'a>,
    atom: &HirAtom,
    clause: &str,
    label: &str,
    diagnostics: &mut Vec<String>,
    solver_opt: Option<&Solver<'a>>,
) -> Result<ClauseLoweringOutcome<'a>, MumeiError> {
    let clause = normalize_foreign_boolean_literals(clause);
    let trimmed = clause.trim();
    if trimmed.is_empty() || trimmed == "true" {
        return Ok(ClauseLoweringOutcome::Trivial);
    }
    let marks = super::translator::obligation_marks(vc);
    let clause_ast = match crate::parser::parse_expression_checked(trimmed) {
        Ok(ast) => ast,
        Err(failures) => {
            let err = failures.join("; ");
            push_skip_warning(
                diagnostics,
                unsupported_clause_warning(label, trimmed, &err),
            );
            super::translator::discard_obligations_since(vc, marks);
            return Ok(ClauseLoweringOutcome::Skipped);
        }
    };
    let clause_z3 =
        match crate::verification::translator::z3_types::with_array_shared_markers_restored(
            env,
            |env| expr_to_z3_with_domain_obligations(vc, &clause_ast, env, solver_opt),
        ) {
            Ok(value) => value,
            // Dropping a requires would quietly weaken the assumptions and could
            // turn into a plain failure; keep the atom unverifiable instead.
            Err(err)
                if label == "requires"
                    && err
                        .to_string()
                        .contains(QUANTIFIER_DEPENDENT_CALL_UNSUPPORTED) =>
            {
                return Err(err);
            }
            Err(err) if is_unsupported_clause_error(&err) => {
                push_skip_warning(
                    diagnostics,
                    unsupported_clause_warning(label, trimmed, &err),
                );
                super::translator::discard_obligations_since(vc, marks);
                return Ok(ClauseLoweringOutcome::Skipped);
            }
            // Termination errors carry a counterexample that the generic
            // rewrap below would drop; propagate them unchanged.
            Err(err)
                if err.is_encoding_error()
                    || format!("{err}").contains("Termination measure violation") =>
            {
                return Err(err);
            }
            Err(err) => {
                return Err(MumeiError::verification_at(
                    format!("failed to lower {} clause '{}': {}", label, trimmed, err),
                    atom.atom.span.clone(),
                ));
            }
        };
    let Some(clause_bool) = clause_z3.as_bool() else {
        return Err(MumeiError::encoding_error(
            format!("{} clause '{}' must lower to boolean", label, trimmed),
            atom.atom.span.clone(),
        ));
    };
    Ok(ClauseLoweringOutcome::Lowered(clause_bool))
}

fn resource_exhaustion_without_rejection(
    error: Option<&MumeiError>,
    span: &Span,
) -> Option<MumeiError> {
    if error.is_some_and(|error| error.verdict() == Some(VerdictKind::Rejected)) {
        return None;
    }
    super::resource_limit::exhaustion_error(span)
}

pub(crate) fn verify_inner(
    hir_atom: &HirAtom,
    output_dir: &Path,
    module_env: &ModuleEnv,
    options: VerifyInnerOptions<'_>,
) -> MumeiResult<(
    Vec<InferredInvariant>,
    Vec<serde_json::Value>,
    VerificationAssuranceMetadata,
)> {
    super::phase_artifacts::begin_atom(&hir_atom.atom.span.file, &hir_atom.atom.name);
    let result = verify_inner_impl(hir_atom, output_dir, module_env, options);
    let result = if let Some(error) =
        resource_exhaustion_without_rejection(result.as_ref().err(), &hir_atom.atom.span)
    {
        let atom = &hir_atom.atom;
        save_visualizer_report(
            output_dir,
            "inconclusive",
            &atom.name,
            "N/A",
            "N/A",
            &error.to_string(),
            None,
            "resource_limit",
            None,
            Some(&atom.span),
            None,
            None,
            None,
            None,
            None,
        );
        Err(error)
    } else {
        result
    };
    if let Err(err) = &result {
        if err.is_encoding_error() {
            let atom = &hir_atom.atom;
            save_visualizer_report(
                output_dir,
                "failed",
                &atom.name,
                "N/A",
                "N/A",
                &err.to_string(),
                None,
                FAILURE_ENCODING_ERROR,
                Some(&json!({ "failure_type": FAILURE_ENCODING_ERROR })),
                Some(&atom.span),
                None,
                None,
                None,
                None,
                None,
            );
        }
    }
    super::phase_artifacts::finish_atom(&result);
    result
}

pub(crate) fn verify_inner_for_vacuity(
    hir_atom: &HirAtom,
    output_dir: &Path,
    module_env: &ModuleEnv,
    options: &VerifyInnerOptions<'_>,
) -> MumeiResult<()> {
    let mut nested_options = options.clone();
    nested_options.enable_vacuity_check = false;
    let _capture_suspension = super::phase_artifacts::suspend_capture();
    verify_inner_impl(hir_atom, output_dir, module_env, nested_options).map(|_| ())
}

fn verify_inner_impl(
    hir_atom: &HirAtom,
    output_dir: &Path,
    module_env: &ModuleEnv,
    options: VerifyInnerOptions<'_>,
) -> MumeiResult<(
    Vec<InferredInvariant>,
    Vec<serde_json::Value>,
    VerificationAssuranceMetadata,
)> {
    let vacuity_options = options.clone();
    let VerifyInnerOptions {
        timeout_ms,
        global_max_unroll,
        enable_spurious_detection,
        enable_vacuity_check,
        ieee754_f64,
        bitvec_i64,
        check_i64_overflow,
        property_based_config,
        ignore_ambient_verification_timeout,
        task_id,
        generation_id: _generation_id,
    } = options;
    let timeout_ms = if ignore_ambient_verification_timeout {
        timeout_ms
    } else {
        orchestration_timeout_ms_from_env().unwrap_or(timeout_ms)
    };
    let atom = &hir_atom.atom;
    reject_struct_projection_path_collisions(module_env, atom)?;
    reject_parameter_projection_slot_collisions(module_env, atom)?;
    reject_resource_state_shadowing(atom, &hir_atom.body_stmt, module_env)?;
    if let Some(value) = unsupported_semantics_value(atom) {
        return Err(MumeiError::verification_at(
            format!(
                "atom '{}' declares an unknown semantics mode '{}'",
                atom.name, value
            ),
            atom.span.clone(),
        )
        .with_help(format!(
            "supported values: {}",
            SUPPORTED_SEMANTICS.join(", ")
        )));
    }
    // An atom whose contract only has a meaning under two's complement wrapping
    // is always verified with the `BV(64)` encoding, whatever entry point the
    // caller used (`verify`, `run`, `publish`, the LSP, …): the `Int` encoding
    // cannot lower it at all. Every other atom keeps the default encoding
    // unless the caller asked for `--bitvec-i64`.
    let bitvec_i64_global = bitvec_i64;
    let bitvec_i64 = bitvec_i64 || atom_requires_bitvector_semantics_in_module(atom, module_env);

    let mut metrics = VerificationMetrics::new(&atom.name);
    metrics.task_id = task_id;
    let mut diagnostics = Vec::new();

    // ジェネリック atom は単相化後に検証される
    // 例: pipe<E: Effect> は検証スキップ、pipe<FileWrite> が検証対象
    if !atom.type_params.is_empty() {
        return Ok((
            Vec::new(),
            Vec::new(),
            VerificationAssuranceMetadata::default(),
        ));
    }

    // Nested arrays (`[[T]]` params / return types) have no encoding: an
    // element select yields a Z3 `Array`, which no scalar operation can
    // consume, so a phantom `Int` element sort would encode a different
    // program than the one written — a wrong-verify. Reject the signature
    // before any clause is lowered. `[Str]` and the scalar element sorts are
    // unaffected (element names like "Str" never start with '[').
    {
        let bad_nested = atom
            .params
            .iter()
            .filter_map(|param| param.type_name.as_deref())
            .chain(atom.return_type.as_deref())
            .filter(|ty| ty.starts_with('[') && ty.ends_with(']'))
            .any(|ty| array_element_type_from_annotation(Some(ty), module_env).starts_with('['));
        if bad_nested {
            return Err(MumeiError::type_error_at(
                format!(
                    "atom '{}' uses a nested array type ('[[T]]'), which verification does not support",
                    atom.name
                ),
                atom.span.clone(),
            )
            .with_help(
                "bind inner arrays to their own names and verify them separately, or flatten the signature to a scalar element type",
            ));
        }
    }

    // Phase 0-units: 単位型（units of measure）の一致検査。AST 上の純粋な型検査で、
    // Z3 エンコードや MIR には影響しない。不一致は TypeError として証明前に拒否する。
    let phase_start = std::time::Instant::now();
    verify_unit_consistency(atom, &hir_atom.body_stmt, module_env)?;
    metrics.record_phase("Phase 0-units: unit consistency", phase_start.elapsed());

    // Phase 0-nominal: 構造体の名前的型検査。parser 以降は struct を構造的に扱う
    // ため、同レイアウトの別名 struct はここで区別する。trusted atom も対象。
    let phase_start = std::time::Instant::now();
    verify_nominal_struct_types(atom, &hir_atom.body_stmt, module_env)?;
    metrics.record_phase(
        "Phase 0-nominal: nominal struct types",
        phase_start.elapsed(),
    );

    if atom.trust_level == TrustLevel::Verified
        || (atom.trust_level == TrustLevel::Unverified
            && (atom.requires.trim() != "true"
                || atom.ensures.trim() != "true"
                || !atom.covers.is_empty()))
    {
        check_clause_names(atom, module_env)?;
    }

    // Phase 0a: 仕様健全性チェック（proof attempt 前の requires/ensures/refinement SAT）
    let phase_start = std::time::Instant::now();
    let spec_result = check_spec_satisfiability_with_timeout(
        atom,
        module_env,
        property_based_config,
        ieee754_f64,
        bitvec_i64_global,
        timeout_ms,
    );
    if let Some(error) = super::resource_limit::exhaustion_error(&atom.span) {
        return Err(error);
    }
    if let Err(err) = spec_result {
        if matches!(
            err.kind.as_str(),
            FAILURE_ENCODING_ERROR | "spec_not_boolean" | "spec_lowering_failed"
        ) {
            return Err(MumeiError::encoding_error(err.message, err.span));
        }
        let diagnostic = format!("{}: {}", err.kind, err.message);
        // Surface the requires-region SAT witness captured during spec
        // validation, when one exists. The witness is scaffolding evidence for
        // requires-region non-emptiness only — never correctness, adequacy,
        // detection, separation, or semantic-equivalence evidence. UNSAT,
        // unknown, and timeout outcomes carry no witness, and witness absence
        // is never a success signal.
        let contradiction_extra_fields = err.requires_witness.as_ref().map(|witness| {
            let mut fields = serde_json::json!({
                "requires_witness": witness,
                "requires_witness_boundary": "requires-region non-emptiness scaffolding only — not correctness, adequacy, detection, separation, or semantic equivalence evidence",
            });
            if let Some(provenance) = err.requires_witness_provenance.as_ref() {
                fields["requires_witness_provenance"] = provenance.clone();
            }
            fields
        });
        save_visualizer_report(
            output_dir,
            "failed",
            &atom.name,
            "N/A",
            "N/A",
            &err.to_string(),
            None,
            &err.kind,
            None,
            Some(&err.span),
            None,
            None,
            None,
            Some(&[diagnostic]),
            contradiction_extra_fields.as_ref(),
        );
        let error =
            MumeiError::verification_at(err.to_string(), err.span.clone()).with_help(format!(
                "SpecValidation failed before proof attempt (kind: {}, constraints: {:?}). {} Suggested fix: {}",
                err.kind, err.constraints, err.natural_language_explanation, err.suggested_fix
            ));
        let error = if matches!(err.kind.as_str(), "requires_unsat" | "ensures_unsat") {
            error.with_verdict(VerdictKind::Rejected)
        } else {
            error
        };
        return Err(error);
    }
    metrics.record_phase("Phase 0a: spec validation", phase_start.elapsed());

    // consume が signature (`consume x: T`) と `consume x;` 句の両方で宣言
    // されている二重宣言は、信頼レベルに関わらず型エラーとする。
    // trusted atom は下の Phase 0 で早期 return するため、ここで先に検査する。
    if atom.has_consumed_params() {
        for param in &atom.params {
            if param.consume && atom.consumed_params.iter().any(|n| n == &param.name) {
                return Err(MumeiError::type_error_at(
                    format!(
                        "parameter '{}' is declared consume twice in atom '{}': both in the signature and in a `consume:` clause",
                        param.name, atom.name
                    ),
                    atom.span.clone(),
                ));
            }
        }
    }

    // Phase 0: 信頼レベルチェック（Trust Boundary）
    if write_body_skip_report(atom, output_dir, &diagnostics) {
        return Ok((
            Vec::new(),
            Vec::new(),
            VerificationAssuranceMetadata::default(),
        ));
    }

    #[cfg(feature = "otel")]
    let _z3_span = tracing::info_span!(
        "mumei.z3.solve",
        atom_name = %atom.name,
        timeout_ms = timeout_ms,
    )
    .entered();

    // Phase 1a: リソース階層検証（デッドロック防止）
    let phase_start = std::time::Instant::now();
    for param in &atom.params {
        for resource in param.fn_contract_resources.iter().flatten() {
            if !atom.resources.contains(resource) {
                return Err(MumeiError::verification_at(
                    format!(
                        "Callback contract for {}.{} allows resource '{}' not declared by the atom",
                        atom.name, param.name, resource,
                    ),
                    atom.span.clone(),
                ));
            }
        }
    }
    verify_resource_hierarchy(atom, module_env)?;
    metrics.record_phase("Phase 1a: resource hierarchy", phase_start.elapsed());

    // Phase 1f: エフェクト包含検証（副作用安全性）
    let phase_start = std::time::Instant::now();
    if let Err(e) = verify_effect_containment(atom, &hir_atom.body_stmt, module_env) {
        // Save structured effect violation report for self-healing integration.
        // Extract missing effects from the error to produce a structured report.
        let allowed_leaves = module_env.resolve_leaf_effects_from_effects(&atom.effects);
        let caller_effect_names: Vec<String> =
            atom.effects.iter().map(|e| e.name.clone()).collect();

        // まず callee ベースの違反を探す（effect_propagation）
        let callees = collect_callees_stmt(&hir_atom.body_stmt);
        let mut missing_all: Vec<String> = Vec::new();
        let mut violating_callee = String::new();
        let mut callee_effs: Vec<String> = Vec::new();
        for callee_name in &callees {
            if let Some(callee_atom) = module_env.get_atom(callee_name) {
                if !callee_atom.effects.is_empty() {
                    let callee_leaves =
                        module_env.resolve_leaf_effects_from_effects(&callee_atom.effects);
                    let missing: Vec<String> = callee_leaves
                        .iter()
                        .filter(|callee_eff| {
                            !allowed_leaves.contains(*callee_eff)
                                && !allowed_leaves
                                    .iter()
                                    .any(|allowed| module_env.is_subeffect(callee_eff, allowed))
                        })
                        .cloned()
                        .collect();
                    if !missing.is_empty() {
                        violating_callee = callee_name.clone();
                        callee_effs = callee_atom.effects.iter().map(|e| e.name.clone()).collect();
                        missing_all = missing;
                        break;
                    }
                }
            }
        }
        if !missing_all.is_empty() {
            save_effect_propagation_report(
                output_dir,
                &atom.name,
                &violating_callee,
                &caller_effect_names,
                &callee_effs,
                &missing_all,
            );
        } else {
            // callee ループでは見つからなかった場合、atom_ref / capability パラメータの
            // effect_set 違反を確認する
            for param in &atom.params {
                if let Some(ref type_ref) = param.type_ref {
                    if type_ref.carries_effects() {
                        if let Some(ref effect_set) = type_ref.effect_set {
                            let param_leaves = module_env.resolve_leaf_effects(effect_set);
                            let missing: Vec<String> = param_leaves
                                .iter()
                                .filter(|eff| {
                                    !allowed_leaves.contains(*eff)
                                        && !allowed_leaves
                                            .iter()
                                            .any(|allowed| module_env.is_subeffect(eff, allowed))
                                })
                                .cloned()
                                .collect();
                            if !missing.is_empty() {
                                save_effect_polymorphism_report(
                                    output_dir,
                                    &atom.name,
                                    if type_ref.is_capability_type() {
                                        "capability"
                                    } else {
                                        "function"
                                    },
                                    &param.name,
                                    effect_set,
                                    &caller_effect_names,
                                    &missing,
                                );
                                break;
                            }
                        }
                    }
                }
            }
        }
        return Err(e);
    }
    metrics.record_phase("Phase 1f: effect containment", phase_start.elapsed());

    // Phase 1f-1: Replayability — non-deterministic effects (Random/Clock/ExternalInput)
    // must be received through an explicit witness parameter and threaded into
    // every perform, so the same inputs reproduce the same trace.
    let phase_start = std::time::Instant::now();
    verify_replayability(atom, &hir_atom.body_stmt, module_env, output_dir)?;
    verify_perform_result_use(atom, &hir_atom.body_stmt, module_env)?;
    metrics.record_phase("Phase 1f-1: replayability", phase_start.elapsed());

    // Phase 1b: 有界モデル検査（ループ内 acquire パターン）
    let phase_start = std::time::Instant::now();
    verify_bmc_resource_safety(atom, &hir_atom.body_stmt, module_env, global_max_unroll)?;
    metrics.record_phase("Phase 1b: BMC resource safety", phase_start.elapsed());

    // Phase 1c: 再帰的 async 呼び出しの深度検証
    let phase_start = std::time::Instant::now();
    verify_async_recursion_depth(atom, &hir_atom.body_stmt, module_env)?;
    metrics.record_phase("Phase 1c: async recursion depth", phase_start.elapsed());

    // Phase 1d: atom レベル invariant の帰納的検証
    let phase_start = std::time::Instant::now();
    if let Some(ref invariant_expr) = atom.invariant {
        verify_atom_invariant(
            atom,
            &hir_atom.body_stmt,
            invariant_expr,
            module_env,
            ieee754_f64,
            bitvec_i64,
        )?;
    }
    metrics.record_phase("Phase 1d: atom invariant", phase_start.elapsed());

    // Phase 1e: Call Graph サイクル検知（間接再帰の検出）
    let phase_start = std::time::Instant::now();
    verify_call_graph_cycles(atom, module_env)?;
    metrics.record_phase("Phase 1e: call graph cycles", phase_start.elapsed());

    // Phase 1f-2: エフェクト整合性チェック（宣言 vs 推論、警告レベル）
    // Note: verify_effect_consistency always returns Ok(()) — warnings are emitted
    // via eprintln! inside the function itself.
    let _ = verify_effect_consistency(atom, module_env);

    // Phase 1g: エフェクトパラメータ制約検証
    let phase_start = std::time::Instant::now();
    verify_effect_params(atom, module_env)?;
    metrics.record_phase("Phase 1g: effect params", phase_start.elapsed());

    // Phase 1h-2: structured concurrency ownership analysis.
    // MIR lowering flattens `task_group` children into a sequential chain, so
    // it cannot see concurrent interleaving or `task_group:any` cancellation.
    // This AST-level pass rejects concurrent double moves, moves that race with
    // a sibling's use, unsynchronised shared writes, and parent uses of values
    // a child consumed or of writes a cancelled child may never have performed.
    // It runs before 1h so the task-group-specific diagnostic is not pre-empted
    // by the generic MIR move error.
    let phase_start = std::time::Instant::now();
    verify_task_ownership(atom, &hir_atom.body_stmt, module_env)?;
    metrics.record_phase(
        "Phase 1h-2: structured concurrency ownership",
        phase_start.elapsed(),
    );

    // Phase 1h: MIR-based move analysis (Phase 4c integrated)
    // Lower HIR to MIR and run forward dataflow move analysis.
    // Copy types (Int, Nat, Bool, f64, etc.) are distinguished from Move types
    // via the Movability field on LocalDecl. Copy types are never consumed by
    // Rvalue::Use, so violations are only reported for Move types.
    // Move type violations are hard errors; Copy type false positives are eliminated.
    let phase_start = std::time::Instant::now();
    let mut mir_body = crate::mir::lower_hir_to_mir_with_env(hir_atom, Some(module_env));
    if !mir_body.unbound_names.is_empty() {
        return Err(MumeiError::encoding_error(
            format!(
                "unresolved variable(s) in body: {} — every name must be a parameter, \
                 a `let`/`assign` binding, or a match-arm binding",
                mir_body.unbound_names.join(", ")
            ),
            atom.span.clone(),
        ));
    }

    let move_conflict_locals: Vec<(crate::mir::Local, crate::mir::BasicBlockId)> = Vec::new();
    if mir_body.check_analysis_budget().is_ok() {
        // Insert drops before move analysis so a local consumed on one branch
        // but merely unused on the other is dead on both paths at the merge —
        // otherwise `let r = …; if c { r } else { 0 }` is a spurious
        // ConflictingMerge (r moved into the result on the then-path, still
        // alive-but-dead on the else-path).
        let liveness = crate::mir_analysis::compute_liveness(&mir_body);
        crate::mir_analysis::insert_drops(&mut mir_body, &liveness);
        let move_result = crate::mir_analysis::analyze_moves(&mir_body);
        let callee_modes = module_env
            .atoms
            .iter()
            .map(|(name, callee)| {
                let modes = callee
                    .params
                    .iter()
                    .map(|param| {
                        if param.is_ref_mut {
                            crate::mir::MirParamMode::Mut
                        } else if param.is_ref {
                            crate::mir::MirParamMode::Shared
                        } else if callee.consumes_param(&param.name) {
                            crate::mir::MirParamMode::Consume
                        } else {
                            crate::mir::MirParamMode::Owned
                        }
                    })
                    .collect();
                (name.clone(), modes)
            })
            .collect();
        if let Some(violation) =
            crate::mir_analysis::check_borrows_with_callees(&mir_body, &move_result, &callee_modes)
                .first()
        {
            return Err(MumeiError::verification(format!(
                "borrow check failed in '{}': {}",
                atom.name, violation.message
            )));
        }
        if let Some(name) =
            crate::mir_analysis::find_dynamic_borrowing_atom_ref(&hir_atom.body_stmt, module_env)
        {
            return Err(MumeiError::verification(format!(
                "borrow check failed in '{}': cannot take 'atom_ref({name})' as a value: \
                 '{name}' has borrowing/consuming parameters (ref/ref mut/consume) and can \
                 only be invoked directly via call(atom_ref({name}), ...)",
                atom.name
            )));
        }
        if let Some(v) = move_result.violations.first() {
            // Look up the local's name for better error messages
            let local_name = mir_body
                .locals
                .iter()
                .find(|d| d.local == v.local)
                .and_then(|d| d.name.clone())
                .unwrap_or_else(|| format!("_{}", v.local.0));
            match v.kind {
                crate::mir_analysis::MoveViolationKind::UseAfterMove => {
                    return Err(MumeiError::verification(format!(
                        "use of moved value `{}`: Local({}) was used after being moved in block {}",
                        local_name, v.local.0, v.block_id
                    )));
                }
                crate::mir_analysis::MoveViolationKind::DoubleMove => {
                    return Err(MumeiError::verification(format!(
                        "value `{}` moved twice: Local({}) was moved more than once in block {}",
                        local_name, v.local.0, v.block_id
                    )));
                }
                crate::mir_analysis::MoveViolationKind::ConflictingMerge => {
                    return Err(MumeiError::verification(format!(
                        "conflicting ownership of `{}`: Local({}) is alive on one control-flow path \
                         but consumed on another at merge point (block {})",
                        local_name, v.local.0, v.block_id
                    )));
                }
            }
        }
    }
    metrics.record_phase("Phase 1h: MIR move analysis", phase_start.elapsed());

    let mut assurance_metadata = VerificationAssuranceMetadata::default();

    // Phase 1i: Vacuity checking via mutation testing
    let phase_start = std::time::Instant::now();
    if enable_vacuity_check && mir_body.check_analysis_budget().is_ok() {
        match crate::verification::vacuity::check_spec_vacuity_for_hir_with_options(
            atom,
            hir_atom,
            &mir_body,
            module_env,
            10,
            &vacuity_options,
        ) {
            Ok(result) => {
                assurance_metadata.vacuity = Some(VacuityAssuranceMetadata {
                    total_mutations_tested: result.total_mutations_tested,
                    killed_mutations: result.killed_mutations,
                    survived_mutations: result.survived_mutations,
                    unanalyzable_mutations: result.unanalyzable_mutations,
                });
                eprintln!(
                    "  ✓ Vacuity check passed for '{}': tested {}, killed {}, survived {}, unanalyzable {}",
                    atom.name,
                    result.total_mutations_tested,
                    result.killed_mutations,
                    result.survived_mutations,
                    result.unanalyzable_mutations
                );
            }
            Err(vacuity_err) => {
                return Err(MumeiError::verification_at(
                    vacuity_err.reason,
                    atom.span.clone(),
                ));
            }
        }
    }
    metrics.record_phase("Phase 1i: vacuity checking", phase_start.elapsed());

    // Phase 1j: Temporal effect verification (stateful effects)
    // Build state machines from effect_defs and run forward dataflow analysis
    // on the MIR to verify that perform operations occur in valid states.
    let phase_start = std::time::Instant::now();
    let mut skipped_temporal_merges = Vec::new();
    let mut skipped_temporal_state_limits = Vec::new();
    {
        let mut state_machines: std::collections::HashMap<
            String,
            crate::mir_analysis::EffectStateMachine,
        > = std::collections::HashMap::new();
        let mut state_machine_errors: std::collections::HashMap<
            String,
            crate::mir_analysis::EffectStateMachineError,
        > = std::collections::HashMap::new();

        // Build state machines from all known effect_defs
        for (name, def) in &module_env.effect_defs {
            match crate::mir_analysis::EffectStateMachine::try_from_effect_def(def) {
                Ok(Some(sm)) => {
                    state_machines.insert(name.clone(), sm);
                }
                Ok(None) => {}
                Err(err) => {
                    state_machine_errors.insert(name.clone(), err);
                }
            }
        }
        // Also check effects map
        for (name, def) in &module_env.effects {
            if !state_machines.contains_key(name) && !state_machine_errors.contains_key(name) {
                match crate::mir_analysis::EffectStateMachine::try_from_effect_def(def) {
                    Ok(Some(sm)) => {
                        state_machines.insert(name.clone(), sm);
                    }
                    Ok(None) => {}
                    Err(err) => {
                        state_machine_errors.insert(name.clone(), err);
                    }
                }
            }
        }

        // Fail closed on oversized or malformed stateful effects referenced by this atom.
        if !state_machine_errors.is_empty() {
            let mut referenced_effects: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for eff in &atom.effects {
                referenced_effects.insert(eff.name.clone());
            }
            for effect_name in atom.effect_pre.keys().chain(atom.effect_post.keys()) {
                referenced_effects.insert(effect_name.clone());
            }
            for block in &mir_body.blocks {
                for stmt in &block.statements {
                    match stmt {
                        crate::mir::MirStatement::Assign(
                            _,
                            crate::mir::Rvalue::Perform { effect, .. },
                        ) => {
                            referenced_effects.insert(effect.clone());
                        }
                        crate::mir::MirStatement::Assign(
                            _,
                            crate::mir::Rvalue::Call { func, .. },
                        ) => {
                            if let Some(callee_atom) = module_env.atoms.get(func) {
                                for eff in &callee_atom.effects {
                                    referenced_effects.insert(eff.name.clone());
                                }
                                for effect_name in callee_atom
                                    .effect_pre
                                    .keys()
                                    .chain(callee_atom.effect_post.keys())
                                {
                                    referenced_effects.insert(effect_name.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }

            for effect_name in &referenced_effects {
                if let Some(err) = state_machine_errors.get(effect_name) {
                    match err {
                        crate::mir_analysis::EffectStateMachineError::TooManyStates { .. } => {
                            let message = format!("{TEMPORAL_STATE_LIMIT_MESSAGE}: {err}");
                            eprintln!("  ⚠️  {message}");
                            diagnostics.push(format!("warning: {message}"));
                            skipped_temporal_state_limits.push(message);
                        }
                        crate::mir_analysis::EffectStateMachineError::DuplicateTransition {
                            ..
                        }
                        | crate::mir_analysis::EffectStateMachineError::UndeclaredInitialState {
                            ..
                        }
                        | crate::mir_analysis::EffectStateMachineError::UndeclaredTransitionState {
                            ..
                        } => {
                            return Err(MumeiError::verification_at(
                                format!("Invalid stateful effect declaration: {err}"),
                                atom.span.clone(),
                            ));
                        }
                    }
                }
            }
        }

        // Modular Verification: Override initial states from effect_pre contracts
        for (effect_name, pre_state) in &atom.effect_pre {
            if let Some(sm) = state_machines.get_mut(effect_name) {
                if sm.states.contains(pre_state) {
                    sm.initial_state = pre_state.clone();
                } else {
                    return Err(MumeiError::verification(format!(
                        "effect_pre: state '{}' is not a valid state for effect '{}' (valid states: {:?})",
                        pre_state, effect_name, sm.states
                    )));
                }
            } else if !state_machine_errors.contains_key(effect_name) {
                eprintln!(
                    "  ⚠️  effect_pre: no state machine found for effect '{}' (stateless effects are ignored)",
                    effect_name
                );
            }
        }

        if !state_machines.is_empty() && mir_body.check_analysis_budget().is_ok() {
            // Build callee effect contracts for cross-atom composition
            let mut callee_contracts: std::collections::HashMap<
                String,
                crate::mir_analysis::AtomEffectContract,
            > = std::collections::HashMap::new();
            for (atom_name, callee_atom) in &module_env.atoms {
                if !callee_atom.effect_pre.is_empty() || !callee_atom.effect_post.is_empty() {
                    callee_contracts.insert(
                        atom_name.clone(),
                        crate::mir_analysis::AtomEffectContract {
                            effect_pre: callee_atom.effect_pre.clone(),
                            effect_post: callee_atom.effect_post.clone(),
                        },
                    );
                }
            }
            let temporal_result = crate::mir_analysis::analyze_temporal_effects_with_contracts(
                &mir_body,
                &state_machines,
                if callee_contracts.is_empty() {
                    None
                } else {
                    Some(&callee_contracts)
                },
            );

            for v in &temporal_result.violations {
                match v.kind {
                    crate::mir_analysis::TemporalViolationKind::InvalidPreState => {
                        // Hard error: operation performed in wrong state
                        return Err(MumeiError::verification(format!(
                            "Temporal effect violation (InvalidPreState): '{}' operation '{}' requires state '{}' \
                             but current state is '{}' (block {})",
                            v.effect, v.operation, v.expected_state, v.actual_state, v.block_id
                        )));
                    }
                    crate::mir_analysis::TemporalViolationKind::ConflictingState => {
                        // Plan 20: Z3 Int Sort constraint generation for conflicting
                        // states at merge points.  We encode each state as an integer
                        // and ask Z3 whether both predecessor states can be satisfied
                        // simultaneously — if UNSAT the conflict is irreconcilable.

                        // Look up the state machine for this effect.
                        if let Some(sm) = state_machines.get(&v.effect) {
                            let expected_int = encode_effect_state(sm, &v.expected_state);
                            let actual_int = encode_effect_state(sm, &v.actual_state);

                            // Only proceed if both states are known.
                            if expected_int >= 0 && actual_int >= 0 {
                                // Check constraint budget: each Z3 probe costs ~4
                                // assertions (variable, branch-a, branch-b, equality).
                                // This phase runs before the main solver is created, so
                                // we use mir_body complexity as a proxy budget check.
                                let budget_ok = mir_body.complexity() < DEFAULT_CONSTRAINT_BUDGET;

                                if budget_ok {
                                    // Create a scoped Z3 context + solver for this probe.
                                    let mut z3_cfg = super::resource_limit::config();
                                    z3_cfg.set_timeout_msec(timeout_ms);
                                    let z3_ctx = Context::new(&z3_cfg);
                                    let z3_solver = Solver::new(&z3_ctx);

                                    // Z3 Int variable: __effect_state_{effect}_{block_id}
                                    let var_name =
                                        format!("__effect_state_{}_{}", v.effect, v.block_id);
                                    let state_var = Int::new_const(&z3_ctx, var_name.as_str());

                                    // Assert: state_var == expected (from one branch)
                                    let eq_expected =
                                        state_var._eq(&Int::from_i64(&z3_ctx, expected_int));
                                    // Assert: state_var == actual (from other branch)
                                    let eq_actual =
                                        state_var._eq(&Int::from_i64(&z3_ctx, actual_int));

                                    // Both must hold simultaneously at the merge point.
                                    z3_solver.assert(&eq_expected);
                                    z3_solver.assert(&eq_actual);

                                    // Also constrain variable to valid state range.
                                    let num_states = sm.states.len() as i64;
                                    z3_solver.assert(&state_var.ge(&Int::from_i64(&z3_ctx, 0)));
                                    z3_solver
                                        .assert(&state_var.lt(&Int::from_i64(&z3_ctx, num_states)));

                                    match crate::verification::phase_artifacts::check(&z3_solver) {
                                        SatResult::Unsat => {
                                            // Irreconcilable: the two branches require
                                            // mutually exclusive states → hard error.
                                            return Err(MumeiError::verification(format!(
                                                "Temporal effect conflict (Z3 UNSAT): effect '{}' \
                                                 has irreconcilable states at merge point (block {}): \
                                                 '{}' (={}) vs '{}' (={}). \
                                                 The conflict cannot be resolved.",
                                                v.effect, v.block_id,
                                                v.expected_state, expected_int,
                                                v.actual_state, actual_int,
                                            )));
                                        }
                                        SatResult::Sat => {
                                            // SAT means the states are actually compatible
                                            // (should not normally happen for truly different
                                            // states, but could occur with aliased encodings).
                                            // Emit info diagnostic.
                                            eprintln!(
                                                "  \u{2139}\u{fe0f}  Temporal effect info: '{}' conflicting states \
                                                 at block {} resolved by Z3 (SAT): '{}' vs '{}'.",
                                                v.effect, v.block_id,
                                                v.expected_state, v.actual_state
                                            );
                                        }
                                        SatResult::Unknown => {
                                            // Solver timeout / unknown — keep as warning.
                                            eprintln!(
                                                "  \u{26a0}\u{fe0f}  Temporal effect warning: '{}' conflicting states \
                                                 at block {}: Z3 returned Unknown for '{}' vs '{}'.",
                                                v.effect, v.block_id,
                                                v.expected_state, v.actual_state
                                            );
                                        }
                                    }
                                } else {
                                    let message = format!(
                                        "{TEMPORAL_MERGE_BUDGET_MESSAGE}: effect '{}' at block {}: \
                                         '{}' vs '{}'. Z3 probe skipped (MIR complexity {}, threshold {}).",
                                        v.effect, v.block_id, v.expected_state, v.actual_state,
                                        mir_body.complexity(), DEFAULT_CONSTRAINT_BUDGET,
                                    );
                                    eprintln!("  ⚠️  {message}");
                                    diagnostics.push(format!("warning: {message}"));
                                    skipped_temporal_merges.push(message);
                                }
                            } else {
                                // Unknown state name — fall back to warning.
                                eprintln!(
                                    "  \u{26a0}\u{fe0f}  Temporal effect warning: '{}' has conflicting states \
                                     at merge point (block {}): '{}' vs '{}'. \
                                     State encoding failed.",
                                    v.effect, v.block_id,
                                    v.expected_state, v.actual_state
                                );
                            }
                        } else {
                            // No state machine found — fall back to warning.
                            eprintln!(
                                "  \u{26a0}\u{fe0f}  Temporal effect warning: '{}' has conflicting states \
                                 at merge point (block {}): '{}' vs '{}'. \
                                 No state machine found.",
                                v.effect, v.block_id,
                                v.expected_state, v.actual_state
                            );
                        }
                    }
                    crate::mir_analysis::TemporalViolationKind::UnexpectedFinalState => {
                        // Hard error: effect left in unexpected state at exit
                        return Err(MumeiError::verification(format!(
                            "Temporal effect violation: effect '{}' has final state '{}' \
                             but effect_post declares '{}' (block {})",
                            v.effect, v.actual_state, v.expected_state, v.block_id
                        )));
                    }
                }
            }

            // Modular Verification: Check effect_post contracts against exit states
            if !atom.effect_post.is_empty() {
                for (effect_name, expected_post) in &atom.effect_post {
                    // Validate that the effect has a state machine
                    if !state_machines.contains_key(effect_name) {
                        if !state_machine_errors.contains_key(effect_name) {
                            eprintln!(
                                "  ⚠️  effect_post: no state machine found for effect '{}' (stateless effects are ignored)",
                                effect_name
                            );
                        }
                        continue;
                    }
                    // Validate that the expected post-state is a valid state
                    if let Some(sm) = state_machines.get(effect_name) {
                        if !sm.states.contains(expected_post) {
                            return Err(MumeiError::verification(format!(
                                "effect_post: state '{}' is not a valid state for effect '{}' (valid states: {:?})",
                                expected_post, effect_name, sm.states
                            )));
                        }
                    }
                    // Find the exit state for this effect from the last basic block(s)
                    // that have a Return terminator
                    let mut found_exit = false;
                    for (block_id, exit_map) in &temporal_result.exit_states {
                        let block = &mir_body.blocks[*block_id];
                        if matches!(block.terminator, crate::mir::Terminator::Return(_)) {
                            if let Some(actual_state) = exit_map.get(effect_name) {
                                found_exit = true;
                                if actual_state != expected_post {
                                    return Err(MumeiError::verification(format!(
                                        "Temporal effect violation: effect '{}' has final state '{}' \
                                         but effect_post declares '{}' (block {})",
                                        effect_name, actual_state, expected_post, block_id
                                    )));
                                }
                            }
                        }
                    }
                    if !found_exit {
                        eprintln!(
                            "  ⚠️  effect_post: effect '{}' has no tracked exit state \
                             (no perform operations for this effect in the body)",
                            effect_name
                        );
                    }
                }
            }
        }
    }
    metrics.record_phase("Phase 1j: temporal effects", phase_start.elapsed());

    // ✅ Phase 4c complete (Plan 19): MIR lowering now covers all expression forms
    // (Match, Lambda, Async, Await, Task, TaskGroup, ChanSend, ChanRecv, etc.).
    // Primary move analysis is handled by Phase 1h above (MIR MoveAnalysis).
    // LinearityCtx below is retained only for Z3-level borrow/consume tracking.

    // Sort-aware timeout: if has_string_constraints is true, double the timeout.
    // Z3 String Sort is now integrated for effect parameter constraints.
    // When string constraints are present, solving is significantly slower,
    // so we double the timeout to accommodate.
    let has_string_constraints_cell_pre = std::cell::Cell::new(false);
    // Pre-scan (1): check if any declared effect has Str-typed params with constraints
    // that would need Z3 String Sort (variable params, not constant-folded).
    for eff in &atom.effects {
        let effect_def = module_env
            .effect_defs
            .get(&eff.name)
            .or_else(|| module_env.effects.get(&eff.name));
        if let Some(def) = effect_def {
            if def.constraint.is_some() {
                for p in &eff.params {
                    if !p.is_constant {
                        has_string_constraints_cell_pre.set(true);
                    }
                }
            }
        }
    }
    // Pre-scan (2): also check the body for `perform` expressions with
    // non-constant args whose EffectDef has a constraint. This catches cases
    // where the atom declares `effects: [FileRead("/tmp/")]` (constant) but
    // the body does `perform FileRead.read(some_variable)`.
    fn body_has_symbolic_perform_args(stmt: &Stmt, module_env: &ModuleEnv) -> bool {
        match stmt {
            Stmt::Block(stmts, _) => stmts
                .iter()
                .any(|s| body_has_symbolic_perform_args(s, module_env)),
            Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
                expr_has_symbolic_perform_args(value, module_env)
            }
            Stmt::ArrayStore { index, value, .. } => {
                expr_has_symbolic_perform_args(index, module_env)
                    || expr_has_symbolic_perform_args(value, module_env)
            }
            Stmt::While { cond, body, .. } => {
                expr_has_symbolic_perform_args(cond, module_env)
                    || body_has_symbolic_perform_args(body, module_env)
            }
            Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => {
                body_has_symbolic_perform_args(body, module_env)
            }
            Stmt::TaskGroup { children, .. } => children
                .iter()
                .any(|c| body_has_symbolic_perform_args(c, module_env)),
            Stmt::Expr(e, _) => expr_has_symbolic_perform_args(e, module_env),
            // Plan 8: Cancel statement has no perform args
            Stmt::Cancel { .. } => false,
        }
    }
    fn expr_has_symbolic_perform_args(expr: &Expr, module_env: &ModuleEnv) -> bool {
        match expr {
            Expr::Perform { effect, args, .. } => {
                let effect_def = module_env
                    .effect_defs
                    .get(effect.as_str())
                    .or_else(|| module_env.effects.get(effect.as_str()));
                if let Some(def) = effect_def {
                    if def.constraint.is_some() {
                        for arg in args {
                            if !matches!(arg, Expr::Number(_) | Expr::Float(_)) {
                                return true;
                            }
                        }
                    }
                }
                // Also recurse into args
                args.iter()
                    .any(|a| expr_has_symbolic_perform_args(a, module_env))
            }
            Expr::IfThenElse {
                cond,
                then_branch,
                else_branch,
            } => {
                expr_has_symbolic_perform_args(cond, module_env)
                    || body_has_symbolic_perform_args(then_branch, module_env)
                    || body_has_symbolic_perform_args(else_branch, module_env)
            }
            Expr::Block(stmt) => body_has_symbolic_perform_args(stmt, module_env),
            Expr::BinaryOp(l, _, r) => {
                expr_has_symbolic_perform_args(l, module_env)
                    || expr_has_symbolic_perform_args(r, module_env)
            }
            Expr::Call(_, args) => args
                .iter()
                .any(|a| expr_has_symbolic_perform_args(a, module_env)),
            Expr::Async { body } => body_has_symbolic_perform_args(body, module_env),
            Expr::Await { expr } => expr_has_symbolic_perform_args(expr, module_env),
            Expr::Lambda { body, .. } => body_has_symbolic_perform_args(body, module_env),
            Expr::CallRef { callee, args } => {
                expr_has_symbolic_perform_args(callee, module_env)
                    || args
                        .iter()
                        .any(|a| expr_has_symbolic_perform_args(a, module_env))
            }
            Expr::Match { target, arms } => {
                expr_has_symbolic_perform_args(target, module_env)
                    || arms
                        .iter()
                        .any(|arm| body_has_symbolic_perform_args(&arm.body, module_env))
            }
            // Plan 8: Channel operations — traverse sub-expressions for symbolic perform args
            Expr::ChanSend { channel, value } => {
                expr_has_symbolic_perform_args(channel, module_env)
                    || expr_has_symbolic_perform_args(value, module_env)
            }
            Expr::ChanRecv { channel } => expr_has_symbolic_perform_args(channel, module_env),
            // NOTE: StructInit, FieldAccess, and ArrayAccess contain sub-expressions
            // that could hold nested Perform nodes, but are not recursed into here.
            // This means the pre-scan conservatively under-estimates: if a perform with
            // a variable arg appears inside a struct field initializer, field access base,
            // or array index, the timeout won't be doubled. This is safe (slower, not
            // incorrect) and these patterns are rare in practice.
            _ => false,
        }
    }
    if !has_string_constraints_cell_pre.get()
        && body_has_symbolic_perform_args(&hir_atom.body_stmt, module_env)
    {
        has_string_constraints_cell_pre.set(true);
    }
    fn text_has_string_constraint(expr: &str) -> bool {
        [
            "starts_with(",
            "ends_with(",
            "contains(",
            "not_contains(",
            "is_empty(",
            "index_of(",
            "substr(",
            "char_at(",
        ]
        .iter()
        .any(|needle| expr.contains(needle))
    }
    if !has_string_constraints_cell_pre.get()
        && (text_has_string_constraint(&atom.requires) || text_has_string_constraint(&atom.ensures))
    {
        has_string_constraints_cell_pre.set(true);
    }
    // Detect array-heavy forall constraints (forall over `arr[...]` accesses).
    // These benefit from a longer timeout and model-based quantifier
    // instantiation, mirroring the way String-Sort constraints already
    // double the timeout above.
    let has_array_forall = atom.forall_constraints.iter().any(|q| {
        // Cheap textual heuristic: the parsed condition string contains a
        // `<name>[` token. Avoids paying parse cost twice and matches the
        // common `arr[i]`, `data[k]` shapes used in the std lib.
        q.condition.contains('[')
    }) || (atom.requires.contains('[')
        && (atom.requires.contains("forall(") || atom.requires.contains("exists(")));
    let timeout_multiplier = match (has_string_constraints_cell_pre.get(), has_array_forall) {
        (true, true) => 3,
        (true, false) => 2,
        (false, true) => 3,
        (false, false) => 1,
    };
    let effective_timeout = timeout_ms * timeout_multiplier;
    record_solver_runtime(
        &atom.name,
        SolverRuntimeRecord {
            base_ms: timeout_ms,
            multiplier: timeout_multiplier,
            effective_ms: effective_timeout,
            string_constraints: has_string_constraints_cell_pre.get(),
            array_forall: has_array_forall,
        },
    );

    metrics.timeout_ms = effective_timeout;
    metrics.solver_config_fingerprint = orchestration_solver_config_fingerprint_from_env()
        .unwrap_or_else(|| {
            compute_solver_config_fingerprint(
                effective_timeout,
                !has_array_forall,
                has_string_constraints_cell_pre.get(),
                has_array_forall,
                enable_spurious_detection,
            )
        });

    let mut cfg = super::resource_limit::config();
    cfg.set_timeout_msec(effective_timeout);
    let ctx = Context::new(&cfg);
    let solver = Solver::new(&ctx);
    if has_array_forall {
        configure_array_quantifier_params(&ctx, &solver);
    }
    let nlsat_first = is_nlsat_first_candidate(&detect_logic_fragment_tags(atom, module_env));
    if nlsat_first {
        configure_nlsat_first_params(&ctx, &solver);
    }

    // linearity_ctx is wrapped in RefCell so expr_to_z3/stmt_to_z3 can mutate it
    // without requiring signature changes to every recursive call site.
    let linearity_ctx_cell = std::cell::RefCell::new(LinearityCtx::new());
    let inferred_invariants_cell = std::cell::RefCell::new(Vec::<InferredInvariant>::new());
    // Build EffectCtx from the atom's declared effects (transitively resolved)
    let allowed_effects_set = module_env.resolve_effect_set_from_effects(&atom.effects);
    let effect_ctx_cell = std::cell::RefCell::new(EffectCtx::new(allowed_effects_set));
    // Per-atom constraint budget tracking
    let constraint_count_cell = std::cell::Cell::new(0usize);
    // Sort-aware timeout: flag for Z3 String Sort constraints.
    // Set to true when Z3 String constraints are added during expr_to_z3.
    let has_string_constraints_cell = std::cell::Cell::new(has_string_constraints_cell_pre.get());
    let profiler_cell = std::cell::RefCell::new(IncrementalProfiler::new(&solver, &ctx));
    let mut vc = VCtx {
        ctx: &ctx,
        #[cfg(not(test))]
        solver_timeout_ms: effective_timeout,
        module_env,
        current_atom: Some(atom),
        linearity_ctx: Some(&linearity_ctx_cell),
        inferred_invariants: Some(&inferred_invariants_cell),
        cover_obligations: None,
        spec_domain_obligations: Default::default(),
        tracked_literals: Default::default(),
        effect_ctx: Some(&effect_ctx_cell),
        constraint_count: Some(&constraint_count_cell),
        constraint_budget: DEFAULT_CONSTRAINT_BUDGET,
        has_string_constraints: Some(&has_string_constraints_cell),
        path_cond_stack: std::cell::RefCell::new(Vec::new()),
        in_match_guard_coverage: std::cell::Cell::new(false),
        body_obligation_failures: std::cell::RefCell::new(Vec::new()),
        suppress_obligation_assume: std::cell::Cell::new(false),
        held_resources: std::cell::RefCell::new(std::collections::HashMap::new()),
        acquire_counter: std::cell::RefCell::new(0),
        loop_counter: std::cell::RefCell::new(0),
        profiler: Some(&profiler_cell),
        ieee754_f64,
        bitvec_i64,
        bv_shift_obligations: std::cell::RefCell::new(Vec::new()),
        bv_div_obligations: std::cell::RefCell::new(Vec::new()),
        div_zero_obligations: std::cell::RefCell::new(Vec::new()),
        i64_overflow_obligations: std::cell::RefCell::new(Vec::new()),
        call_result_domain_facts: std::cell::RefCell::new(Vec::new()),
        literal_contains_lemmas: std::cell::RefCell::new(Vec::new()),
        clause_context: std::cell::RefCell::new(Vec::new()),
        enum_sorts: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_enum_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_struct_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_array_elem_types: std::cell::RefCell::new(std::collections::HashMap::new()),
        local_lambdas: std::cell::RefCell::new(std::collections::HashMap::new()),
        callback_bindings: super::higher_order::CallbackEnv::for_atom(atom).into(),
        call_result_lens: std::cell::RefCell::new(std::collections::HashMap::new()),
        call_result_fields: Default::default(),
        contracts_in_instantiation: std::cell::RefCell::new(Vec::new()),
        instantiation_params: std::cell::RefCell::new(Vec::new()),
        recursion: Default::default(),
        fold_functions: Default::default(),
        quantifier_binders: Default::default(),
        call_result_symbols: Default::default(),
        bitvec_i64_global,
        check_i64_overflow: std::cell::Cell::new(false),
        local_int_types: Default::default(),
        refined_operand_types: Default::default(),
    };
    vc.recursion.enabled.set(true);
    let mut env: Env = HashMap::new();

    // Plan 9: Pre-register parameters with correct Z3 Sort based on their base type.
    // Without this, Str-typed parameters without refinement types would be lazily
    // created as Int in expr_to_z3's Variable fallback, causing string operations
    // (concatenation, equality) to silently produce incorrect verification results.
    // This matches the treatment in verify_atom_invariant (line 3206-3218).
    for param in &atom.params {
        let var =
            datatype::param_z3_value_for_vc(&vc, param.name.as_str(), param.type_name.as_deref());
        env.insert(param.name.clone(), var);
        crate::verification::translator::z3_types::seed_struct_array_param_leaves(
            &vc,
            &param.name,
            param.type_name.as_deref(),
            &mut env,
        );
    }

    // Congruent recursive contracts: when this atom declares `decreases` and
    // sits on an eligible SCC, lower its measure once; SCC-internal calls then
    // produce `rec_fn#` applications with a termination obligation each.
    if atom.decreases.is_some() {
        if let Some(scc) = vc.recursive_scc_of(&atom.name) {
            if scc.is_eligible() {
                let mut measures = Vec::new();
                for component in measure_components(atom.decreases.as_deref().unwrap_or("0")) {
                    let measure_ast = parse_expression(&component);
                    let measure =
                        crate::verification::translator::z3_types::with_array_shared_markers_restored(
                            &mut env,
                            |env| expr_to_z3(&vc, &measure_ast, env, None),
                        )?;
                    if measure.as_int().is_none() && measure.as_bv().is_none() {
                        return Err(MumeiError::encoding_error(
                            format!(
                                "decreases clause of '{}' must be an integer expression",
                                atom.name
                            ),
                            atom.span.clone(),
                        ));
                    }
                    measures.push(measure);
                }
                *vc.recursion.current_scc.borrow_mut() = Some(scc);
                *vc.recursion.current_measure.borrow_mut() = Some(measures);
            }
        }
    }

    // Soundness gate (issue #1522): an atom on a recursive call cycle that
    // the congruent recursive-contract setup did not engage must not verify
    // at all. The legacy treatment encodes cycle-internal calls with the
    // callee's own contract assumed — circular reasoning that accepts any
    // postcondition, including impossible ones, since a same-argument
    // self-call never produces a value. Probe evidence: circularity reaches
    // every non-congruent shape — scalar self-calls, recursive-ADT
    // self-calls (`result > 1000000` over an enum parameter verified), and
    // even async atoms bounded by `max_unroll` — so the gate covers
    // unsupported shapes as well; sound recursive-ADT recursion is
    // re-admitted separately through structural termination (see
    // docs/ADT_STRUCTURAL_RECURSION_DESIGN.md).
    if vc.recursion.current_scc.borrow().is_none() {
        if let Some(scc) = vc.recursive_scc_of(&atom.name) {
            // Structural termination admission: recursion over ADTs that
            // descends to a strict substructure at a fixed parameter
            // position in every cycle-internal call terminates by
            // construction (finite trees), so the legacy contract
            // assumption is sound inductive reasoning and the gate does
            // not fire.
            if crate::verification::support::recursion::structural_descent_position(
                vc.module_env,
                &scc,
            )
            .is_some()
            {
                // falls through to legacy encoding, which is sound here
            } else {
                let detail = match &scc.eligibility {
                    RecursiveSccEligibility::NeedsDecreases(missing) => format!(
                        "members are missing `decreases`: {}. Add a `decreases` clause \
                     to every member of the cycle",
                        missing.join(", ")
                    ),
                    RecursiveSccEligibility::InvalidDecreases(reason)
                    | RecursiveSccEligibility::Unsupported(reason) => format!(
                        "the shape is unsupported for congruent recursive contracts: {reason}. \
                     Restructure the recursion or see docs/ADT_STRUCTURAL_RECURSION_DESIGN.md \
                     for the structural-recursion direction"
                    ),
                    RecursiveSccEligibility::Eligible => {
                        "no `decreases` measure is declared. Add one to every member of the \
                     cycle"
                            .to_string()
                    }
                };
                let message = format!(
                    "atom '{}' is on a recursive call cycle ({}) but {detail}. \
                     Recursion without termination evidence cannot be verified: a \
                     cycle-internal call never produces a value, so it cannot evidence \
                     any postcondition.",
                    atom.name,
                    scc.members.join(", ")
                );
                return Err(
                    if matches!(
                        scc.eligibility,
                        RecursiveSccEligibility::InvalidDecreases(_)
                    ) {
                        MumeiError::encoding_error(message, atom.span.clone())
                    } else {
                        MumeiError::verification_at(message, atom.span.clone())
                    },
                );
            }
        }
    }

    seed_tuple_result_components(&vc, &mut env, "result", atom.return_type.as_deref());
    // 構造体を返す atom: param と対称に `result.<field>` のシンボルを事前生成する。
    // body 評価後に返り値のフィールドへ束縛し、Invariant(result) を暗黙の事後条件として課す。
    let struct_return = atom
        .return_type
        .as_deref()
        .and_then(|type_name| module_env.get_struct(type_name));
    let result_struct_fields =
        struct_return.map(|sdef| seed_struct_fields(&vc, &mut env, "result", sdef));
    if let Some(type_name) = atom
        .return_type
        .as_deref()
        .filter(|name| module_env.get_struct(name).is_some())
    {
        vc.local_struct_types
            .borrow_mut()
            .insert("result".to_string(), type_name.to_string());
    }

    // Phase 1h (continued): ConflictingMerge Z3 infrastructure.
    // With Phase 4c Copy/Move type distinction integrated, move violations for
    // Move types are now hard errors (returned above). This loop registers Z3
    // variables for any remaining conflict locals as infrastructure for future
    // ownership constraint integration.
    for (local, block_id) in &move_conflict_locals {
        let var_name = format!("__move_conflict_{}_{}", local.0, block_id);
        let conflict_var = Bool::new_const(&ctx, var_name.as_str());
        solver.assert(&conflict_var);
    }

    // Phase 2b: エフェクト許可セットを Z3 環境に注入
    {
        let allowed_effects = module_env.resolve_effect_set_from_effects(&atom.effects);
        for effect_name in &allowed_effects {
            let allowed_name = format!("__effect_allowed_{}", effect_name);
            env.insert(allowed_name, Bool::from_bool(&ctx, true).into());
        }
    }

    // 1. 量子化制約の処理
    for (q_index, q) in atom.forall_constraints.iter().enumerate() {
        // Fresh const: a same-named atom parameter must not be captured by
        // the quantifier binder. `q.var` is bound to `i` in env while the
        // condition and index expressions are lowered (name-based lookup).
        let i = Int::fresh_const(&ctx, q.var.as_str());
        // Parse start as an expression (supports identifiers, arithmetic, e.g. "n - 1")
        let parse_quantifier_expr = |raw: &str, label: &str| -> MumeiResult<Expr> {
            crate::parser::parse_expression_checked(raw).map_err(|failures| {
                MumeiError::verification_at(
                    format!("unsupported {} '{}': {}", label, raw, failures.join("; ")),
                    atom.span.clone(),
                )
            })
        };
        let start = if let Ok(val) = q.start.parse::<i64>() {
            Int::from_i64(&ctx, val)
        } else {
            let ast = parse_quantifier_expr(&q.start, "quantifier start")?;
            as_int_like(
                &crate::verification::translator::z3_types::with_array_shared_markers_restored(
                    &mut env,
                    |env| expr_to_z3(&vc, &ast, env, None),
                )?,
            )
            .unwrap_or(Int::new_const(&ctx, q.start.as_str()))
        };
        let end = if let Ok(val) = q.end.parse::<i64>() {
            Int::from_i64(&ctx, val)
        } else {
            // Parse end as expression to support `n - 1` etc.
            let ast = parse_quantifier_expr(&q.end, "quantifier end")?;
            as_int_like(
                &crate::verification::translator::z3_types::with_array_shared_markers_restored(
                    &mut env,
                    |env| expr_to_z3(&vc, &ast, env, None),
                )?,
            )
            .unwrap_or(Int::new_const(&ctx, q.end.as_str()))
        };

        let range_cond = Bool::and(&ctx, &[&i.ge(&start), &i.lt(&end)]);
        let old_bound_val = env.insert(q.var.clone(), i.clone().into());
        let expr_ast = parse_quantifier_expr(&q.condition, "quantifier condition")?;
        vc.quantifier_binders
            .borrow_mut()
            .push((q.var.clone(), i.clone().into()));
        let condition_res =
            crate::verification::translator::z3_types::with_array_shared_markers_restored(
                &mut env,
                |env| expr_to_z3(&vc, &expr_ast, env, None),
            );
        vc.quantifier_binders.borrow_mut().pop();
        let condition_z3 = condition_res?.as_bool().ok_or(MumeiError::verification_at(
            "Condition must be boolean",
            atom.span.clone(),
        ))?;

        // Extract `arr[<idx>]` sub-expressions from the forall condition so we
        // can (1) propagate them as explicit Z3 quantifier patterns for
        // E-matching, and (2) expose a "length >= max_index + 1" assumption so
        // downstream ArrayAccess bounds-checks do not flag out-of-bounds on
        // indices that the user has already certified as valid via the forall.
        // Only accesses indexed by the quantified variable can serve as a
        // trigger: Z3 rejects a pattern without the bound variable (e.g.
        // `arr[j]` under `forall i`, where `j` is bound by an inner exists)
        // and hands back a null AST.
        let arr_accesses: Vec<(String, Expr)> = collect_array_accesses(&expr_ast)
            .into_iter()
            .filter(|(_, idx_expr)| expr_mentions_var(idx_expr, &q.var))
            .collect();

        let body = range_cond.implies(&condition_z3);
        let body_exists = Bool::and(&ctx, &[&range_cond, &condition_z3]);

        let quantifier_expr = match q.q_type {
            QuantifierType::ForAll => {
                let mut pattern_asts: Vec<Dynamic> = Vec::new();
                for (arr_name, idx_expr) in &arr_accesses {
                    if let Ok(idx_z3) =
                        crate::verification::translator::z3_types::with_array_shared_markers_restored(
                            &mut env,
                            |env| expr_to_z3(&vc, idx_expr, env, None),
                        )
                    {
                        if let Some(idx_int) = as_int_like(&idx_z3) {
                            let pattern_ast =
                                z3_dynamic_array(&vc, arr_name, &env).select(&idx_int);
                            if is_admissible_trigger(&pattern_ast) {
                                pattern_asts.push(pattern_ast);
                            }
                        }
                    }
                }
                if pattern_asts.is_empty() {
                    z3::ast::forall_const(&ctx, &[&i], &[], &body)
                } else {
                    let pattern_refs: Vec<&dyn z3::ast::Ast> = pattern_asts
                        .iter()
                        .map(|d| d as &dyn z3::ast::Ast)
                        .collect();
                    let pattern = z3::Pattern::new(&ctx, &pattern_refs);
                    z3::ast::forall_const(&ctx, &[&i], &[&pattern], &body)
                }
            }
            QuantifierType::Exists => z3::ast::exists_const(&ctx, &[&i], &[], &body_exists),
        };
        let track_label = format!("track_quantifier_{}", q_index);
        let track_bool = Bool::new_const(&ctx, track_label.as_str());
        vc.assert_and_track(&solver, &quantifier_expr, &track_bool);
        profile_solver_assertion(
            &vc,
            &track_label,
            Some(format!("forall_{}:{}", q_index, atom.span)),
        );

        // Assert a length bound for each array referenced in the forall
        // condition so that ArrayAccess's OOB check does not fail on
        // indices that the forall already certifies as valid. For each
        // `<name>[idx_expr]` under `forall i ∈ [start, end)`, we assert
        // `len_<name> > idx_expr` under the same quantifier. With
        // pattern-matching on `arr[idx]`, Z3 can then conclude
        // `idx < len_<name>` at body usage.
        if q.q_type == QuantifierType::ForAll && !arr_accesses.is_empty() {
            for (access_index, (arr_name, idx_expr)) in arr_accesses.iter().enumerate() {
                // Look up / create the length constant under the same
                // `len_<name>` convention used by `expr_to_z3`'s
                // `Expr::ArrayAccess` OOB check, so the bound we assert here
                // lines up with the check downstream. Previously this was
                // hard-coded to `len_arr`, which happened to work because
                // every std atom today binds a single `arr`, but would silently
                // mis-bind bounds once another array (e.g. `data`, `aux`) is
                // used in a forall condition.
                let len_var = array_len_value(&ctx, &mut env, arr_name, bitvec_i64, Some(&solver));
                if let Ok(idx_z3) =
                    crate::verification::translator::z3_types::with_array_shared_markers_restored(
                        &mut env,
                        |env| expr_to_z3(&vc, idx_expr, env, None),
                    )
                {
                    if let (Some(idx_int), Some(in_bounds)) = (
                        as_int_like(&idx_z3),
                        index_in_bounds(&ctx, &idx_z3, &len_var),
                    ) {
                        let body = range_cond.implies(&in_bounds);
                        let pattern_ast = z3_dynamic_array(&vc, arr_name, &env).select(&idx_int);
                        let len_forall = if is_admissible_trigger(&pattern_ast) {
                            let pattern_refs: Vec<&dyn z3::ast::Ast> =
                                vec![&pattern_ast as &dyn z3::ast::Ast];
                            let pattern = z3::Pattern::new(&ctx, &pattern_refs);
                            z3::ast::forall_const(&ctx, &[&i], &[&pattern], &body)
                        } else {
                            z3::ast::forall_const(&ctx, &[&i], &[], &body)
                        };
                        // Include `access_index` so that each arr[..] access
                        // in a multi-access forall (e.g. `arr[i] <= arr[i + 1]`)
                        // gets a distinct unsat-core tracking label.
                        let track_label = format!(
                            "track_quantifier_{}_{}_len_bound_{}",
                            q_index, arr_name, access_index
                        );
                        let track_bool = Bool::new_const(&ctx, track_label.as_str());
                        vc.assert_and_track(&solver, &len_forall, &track_bool);
                        profile_solver_assertion(
                            &vc,
                            &track_label,
                            Some(format!("forall_{}:{}", q_index, atom.span)),
                        );
                    }
                }
            }
        }
        if let Some(old) = old_bound_val {
            env.insert(q.var.clone(), old);
        } else {
            env.remove(&q.var);
        }
    }

    // 2. 引数（params）に対する精緻型制約の自動適用
    for param in &atom.params {
        if let Some(type_name) = &param.type_name {
            if let Some(refined) = module_env.get_type(type_name) {
                apply_refinement_constraint(
                    &vc,
                    &solver,
                    &param.name,
                    refined,
                    module_env,
                    &mut env,
                )?;
            }
        }
    }

    // 2b. 引数（params）に対する構造体フィールド制約の自動適用
    for param in &atom.params {
        if let Some(type_name) = &param.type_name {
            if let Some(sdef) = module_env.get_struct(type_name) {
                // 構造体の各フィールドをシンボリック変数として env に登録し、制約を適用。
                // ソートは `param_z3_value` に従う（`i64` は bit-vector モードで BV(64)、
                // `f64` は既定 Real / `--ieee754-f64` で Float）ので、`result.<field>`
                // や構造体リテラルのフィールド値と同じエンコーディングになる。
                let param_fields = seed_struct_fields(&vc, &mut env, &param.name, sdef);
                vc.local_struct_types
                    .borrow_mut()
                    .insert(param.name.clone(), type_name.clone());
                // フィールド制約 (`where v ...`) と跨フィールド不変量 (`invariant: <expr>`)
                // を前提として assert
                assume_struct_contract(
                    &vc,
                    &solver,
                    sdef,
                    &param.name,
                    &param_fields,
                    &env,
                    Some(atom.span.to_string()),
                )?;
            }
        }
    }

    // 2c'. 引数（params）の enum 型を `local_enum_types` にシードする —
    // `e.p = v` や `match` のバリアント解決が struct パラメータの
    // `local_struct_types` シードと同じ経路を辿れるようにする。
    for param in &atom.params {
        if let Some(type_name) = &param.type_name {
            let base = module_env.resolve_base_type(type_name);
            if module_env.get_enum(&base).is_some() {
                vc.local_enum_types
                    .borrow_mut()
                    .insert(param.name.clone(), base);
            }
        }
    }

    // 2c''. Int-tag enum params carry the variant-index domain: the Int
    // encoding admits every integer, but only tag values denote a value of
    // the declared enum — assert `0 <= v < n_variants`, the same domain
    // fact match injects for the same target. Finite-ADT params are
    // datatype constants and need no bound.
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let base = module_env.resolve_base_type(type_name);
        let Some(enum_def) = module_env.get_enum(&base) else {
            continue;
        };
        if datatype::uses_datatype_sort(enum_def, module_env) {
            continue;
        }
        let Some(v) = env.get(&param.name).and_then(|d| d.as_int()) else {
            continue;
        };
        let n = enum_def.variants.len() as i64;
        solver.assert(&v.ge(&z3::ast::Int::from_i64(&ctx, 0)));
        solver.assert(&v.lt(&z3::ast::Int::from_i64(&ctx, n)));
    }

    // 2d. Fixed-width scalar params must satisfy their declared domains before
    // a later constructor or match may rely on those domains.
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let Some(value) = env.get(&param.name) else {
            continue;
        };
        if let Some(domain) = datatype::scalar_int_leaf_domain(&vc, type_name, value) {
            solver.assert(&domain);
        }
    }

    // 2d''. Fixed-width leaves of struct params carry the same entry domains
    // as scalar params, so a later enum constructor may rely on them.
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let base = module_env.resolve_base_type(type_name);
        if module_env.get_struct(&base).is_none() {
            continue;
        }
        let Some(leaves) = datatype::field_leaf_types(&base, module_env) else {
            continue;
        };
        let Some(value) = env.get(&param.name) else {
            continue;
        };
        let values = crate::verification::translator::nested_field_bindings(&env, value);
        for (leaf_name, leaf_type) in leaves {
            if leaf_type == "array_len" {
                continue;
            }
            let Some(leaf_value) = values
                .iter()
                .find(|(name, _)| name == &leaf_name)
                .map(|(_, value)| value)
            else {
                continue;
            };
            if let Some(element_type) = leaf_type.strip_prefix("array:") {
                let field_name = format!("{}_{}", param.name, leaf_name);
                let root_length_key =
                    crate::verification::translator::z3_types::array_root_len_key(&field_name);
                let length_key =
                    crate::verification::translator::z3_types::array_len_key(&field_name);
                let length = env
                    .get(&root_length_key)
                    .or_else(|| env.get(&length_key))
                    .cloned()
                    .unwrap_or_else(|| {
                        array_root_len_value(&ctx, &mut env, &field_name, bitvec_i64, Some(&solver))
                    });
                env.insert(root_length_key, length.clone());
                env.insert(length_key, length.clone());
                if let Some(domain) =
                    datatype::array_int_leaf_domain(&vc, leaf_value, &length, element_type)
                {
                    solver.assert(&domain);
                }
            } else if leaf_type.starts_with("enum:") {
                continue;
            } else if let Some(domain) =
                datatype::scalar_int_leaf_domain(&vc, &leaf_type, leaf_value)
            {
                solver.assert(&domain);
            }
        }
    }

    // 2d'. `i128`/`u128` params: same unbounded-`Int` gap — assert the
    // declared width's domain (`0 <= v <= u128::MAX` also carries the
    // unsigned non-negativity `a >= 0` relies on).
    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let (lo, hi) = match module_env.resolve_base_type(type_name).as_str() {
            "i128" => (
                "-170141183460469231731687303715884105728",
                "170141183460469231731687303715884105727",
            ),
            "u128" => ("0", "340282366920938463463374607431768211455"),
            _ => continue,
        };
        let Some(v) = env.get(&param.name).and_then(|d| d.as_int()) else {
            continue;
        };
        solver.assert(&v.ge(&z3::ast::Int::from_str(&ctx, lo).expect("i128 lower bound literal")));
        solver.assert(&v.le(&z3::ast::Int::from_str(&ctx, hi).expect("u128 upper bound literal")));
    }

    // 2e. Enum-typed inputs: `u64`/`u32`/`i32` payload leaves carry the
    // same declared-width domain the bare `u64` assert above gives a
    // scalar param — every enum datatype constant seeded so far (params,
    // bound struct fields, `result`) gets its per-variant leaf bounds.
    datatype::assert_enum_value_domains(&vc, &solver, &env);

    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        crate::verification::translator::z3_types::validate_enum_array_type(&vc, type_name)?;
    }
    let mut result_types = crate::verification::translator::z3_types::tuple_component_types(
        atom.return_type.as_deref(),
    )
    .unwrap_or_default();
    if result_types.is_empty() {
        result_types.extend(atom.return_type.iter().cloned());
    }
    for type_name in result_types {
        crate::verification::translator::z3_types::validate_enum_array_type(&vc, &type_name)?;
    }

    // 2c. 全パラメータに対して配列長シンボルを事前生成
    for param in &atom.params {
        let len_name = array_len_key(&param.name);
        let root_len_name = array_root_len_key(&param.name);
        let is_array = param.type_name.as_deref().is_some_and(|type_name| {
            let resolved = module_env.resolve_base_type(type_name);
            resolved.trim_start().starts_with('[') || resolved.trim_end().ends_with("[]")
        });
        if is_array {
            let len = env
                .get(&root_len_name)
                .or_else(|| env.get(&len_name))
                .cloned()
                .unwrap_or_else(|| {
                    array_root_len_value(&ctx, &mut env, &param.name, bitvec_i64, Some(&solver))
                });
            env.insert(root_len_name, len.clone());
            env.insert(len_name, len);
            continue;
        }
        if env.contains_key(&len_name) {
            continue;
        }
        if let Some(string) = env.get(&param.name).and_then(|value| value.as_string()) {
            let ast =
                unsafe { z3_sys::Z3_mk_seq_length(raw_z3_context(&ctx), string.get_z3_ast()) };
            env.insert(len_name, unsafe { Int::wrap(&ctx, ast) }.into());
        } else {
            array_len_value(&ctx, &mut env, &param.name, bitvec_i64, Some(&solver));
        }
    }

    for param in &atom.params {
        let Some(type_name) = param.type_name.as_deref() else {
            continue;
        };
        let resolved = module_env.resolve_base_type(type_name);
        if !resolved.trim_start().starts_with('[') && !resolved.trim_end().ends_with("[]") {
            continue;
        }
        let (Some(array), Some(length)) =
            (env.get(&param.name), env.get(&array_len_key(&param.name)))
        else {
            continue;
        };
        let element_type =
            crate::verification::translator::z3_types::array_element_type_name(&param.name, &vc);
        if let Some(domain) = datatype::array_int_leaf_domain(&vc, array, length, &element_type) {
            solver.assert(&domain);
        }
    }

    // 2d. 線形性チェック: consumed_params + ref パラメータの Z3 シンボリック Bool 連携
    // consume 宣言されたパラメータに対して is_alive フラグを Z3 上で追跡する。
    // ref パラメータに対しては借用カウントを追跡し、借用中の consume を禁止する。
    // linearity_ctx_cell is shared with VCtx (created above) via RefCell.

    // consume 対象パラメータの登録
    if atom.has_consumed_params() {
        for param_name in &atom.consumed_names() {
            // パラメータが実際に存在するか検証
            if !atom.params.iter().any(|p| p.name == *param_name) {
                return Err(MumeiError::type_error_at(
                    format!(
                        "consume target '{}' is not a parameter of atom '{}'",
                        param_name, atom.name
                    ),
                    atom.span.clone(),
                ));
            }
            // ref / ref mut パラメータは consume できない
            if atom
                .params
                .iter()
                .any(|p| p.name == *param_name && (p.is_ref || p.is_ref_mut))
            {
                let kind = if atom
                    .params
                    .iter()
                    .any(|p| p.name == *param_name && p.is_ref_mut)
                {
                    "ref mut"
                } else {
                    "ref"
                };
                return Err(MumeiError::type_error_at(
                    format!("Cannot consume {} parameter '{}' in atom '{}': {} parameters are borrowed, not owned", kind, param_name, atom.name, kind),
                    atom.span.clone()
                ));
            }
            // LinearityCtx に登録
            linearity_ctx_cell.borrow_mut().register(param_name);

            // Z3 上で is_alive シンボリック Bool を作成し、初期値 true を assert
            let alive_name = format!("__alive_{}", param_name);
            let alive_bool = Bool::new_const(&ctx, alive_name.as_str());
            solver.assert(&alive_bool); // 初期状態: alive = true
            env.insert(alive_name, alive_bool.into());
        }
    }

    // ref / ref mut パラメータの借用登録
    // ref パラメータは読み取り専用で貸し出される。
    // ref mut パラメータは排他的な書き込み参照として貸し出される。
    // 借用中は元の所有者（呼び出し元）が consume/free できない。
    // この制約は呼び出し元の verify() で検証される（Compositional Verification）。
    for param in &atom.params {
        if param.is_ref || param.is_ref_mut {
            // ref/ref mut パラメータを LinearityCtx に登録（借用として）
            linearity_ctx_cell.borrow_mut().register(&param.name);

            // Z3 上で borrowed フラグを作成
            let borrowed_name = format!("__borrowed_{}", param.name);
            let borrowed_bool = Bool::new_const(&ctx, borrowed_name.as_str());
            solver.assert(&borrowed_bool); // 借用中: true
            env.insert(borrowed_name, borrowed_bool.into());

            // ref/ref mut パラメータは consume 不可であることを Z3 で表現
            // __alive_{name} は常に true（借用中は解放不可）
            let alive_name = format!("__alive_{}", param.name);
            let alive_bool = Bool::new_const(&ctx, alive_name.as_str());
            solver.assert(&alive_bool); // ref は常に alive
            env.insert(alive_name, alive_bool.into());

            // ref mut の場合: 排他的アクセス（exclusive）を Z3 で表現
            if param.is_ref_mut {
                let exclusive_name = format!("__exclusive_{}", param.name);
                let exclusive_bool = Bool::new_const(&ctx, exclusive_name.as_str());
                solver.assert(&exclusive_bool); // exclusive = true
                env.insert(exclusive_name, exclusive_bool.into());
            }
        }
    }

    // 3. 前提条件 (requires)
    // NOTE: requires は エイリアシング検証より先に assert する必要がある。
    // requires: x != y; のような制約がエイリアシング検証で活用されるため。
    let body_requires = contract_view(atom, ContractView::BodyRequires);
    if body_requires.trim() != "true" {
        for (req_idx, req_clause) in split_top_level_conjunctions(&body_requires)
            .into_iter()
            .enumerate()
        {
            match lower_clause_with_skip(
                &vc,
                &mut env,
                hir_atom,
                &req_clause,
                "requires",
                &mut diagnostics,
                None,
            )? {
                ClauseLoweringOutcome::Trivial | ClauseLoweringOutcome::Skipped => {}
                ClauseLoweringOutcome::Lowered(req_bool) => {
                    let track_requires_name = format!("track_requires_{req_idx}");
                    let track_requires = Bool::new_const(&ctx, track_requires_name.as_str());
                    vc.assert_and_track(&solver, &req_bool, &track_requires);
                    profile_solver_assertion(&vc, "requires", Some(atom.span.to_string()));
                }
            }
        }
    }

    // Termination obligations recorded while requires lowered without a
    // solver: checked now that the preconditions hold.
    drain_pending_termination(
        &vc,
        &solver,
        atom,
        module_env,
        &env,
        output_dir,
        &diagnostics,
    )?;

    // Checked requires use pre-body values inside each cover's solver frame.
    let pre_body_env = env.clone();

    // 3b. エイリアシング検証 (Aliasing Prevention)
    // requires が assert された後に実行する。
    // これにより requires: x != y; のような制約が Z3 で活用され、
    // 「provably distinct」なパラメータはエイリアシングエラーにならない。
    //
    // ref mut パラメータが存在する場合、同じ型の他の ref/ref mut パラメータ
    // とのエイリアシング（同一データへの複数参照）を禁止する。
    //
    // Rust の借用規則と同等:
    // - &mut T が存在する場合、同じデータへの &T も &mut T も存在できない
    // - &T は複数同時に存在可能
    //
    // Z3 制約:
    // ∀ p1, p2 ∈ params:
    //   p1.is_ref_mut ∧ p1.type == p2.type ∧ p1 ≠ p2
    //   → ¬(p2.is_ref ∨ p2.is_ref_mut)  // エイリアシング禁止
    {
        let ref_mut_params: Vec<&crate::parser::Param> =
            atom.params.iter().filter(|p| p.is_ref_mut).collect();

        for ref_mut_p in &ref_mut_params {
            for other_p in &atom.params {
                if other_p.name == ref_mut_p.name {
                    continue; // 自分自身はスキップ
                }
                // 同じ型の ref または ref mut パラメータがある場合、エイリアシングの可能性
                if (other_p.is_ref || other_p.is_ref_mut)
                    && other_p.type_name == ref_mut_p.type_name
                {
                    // Z3 で同一データへの参照でないことを検証
                    // パラメータが異なる値を持つことを確認
                    // （同じ値を持つ場合、エイリアシングが発生）
                    if let (Some(ref_mut_val), Some(other_val)) =
                        (env.get(&ref_mut_p.name), env.get(&other_p.name))
                    {
                        if let (Some(rm_int), Some(ot_int)) =
                            (as_int_like(ref_mut_val), as_int_like(other_val))
                        {
                            // ref_mut_val == other_val が SAT ならエイリアシングの可能性あり
                            solver.push();
                            solver.assert(&rm_int._eq(&ot_int));
                            if crate::verification::phase_artifacts::check(&solver)
                                == SatResult::Sat
                            {
                                solver.pop(1);
                                let other_kind = if other_p.is_ref_mut { "ref mut" } else { "ref" };
                                return Err(MumeiError::verification_at(
                                    format!(
                                        "Aliasing violation in atom '{}': \
                                         'ref mut {}' and '{} {}' may reference the same data (type: {}). \
                                         A mutable reference requires exclusive access — \
                                         no other references to the same data are allowed.\n  \
                                         Hint: Use different types, or ensure the values are provably distinct \
                                         via requires.",
                                        atom.name, ref_mut_p.name, other_kind, other_p.name,
                                        ref_mut_p.type_name.as_deref().unwrap_or("unknown")
                                    ),
                                    atom.span.clone()
                                ));
                            }
                            solver.pop(1);
                        }
                    }
                }
            }
        }
    }

    // 4. ボディの検証
    let phase_start = std::time::Instant::now();
    check_resource_initial_state(&vc, &mut env, &solver)?;
    vc.check_i64_overflow.set(check_i64_overflow);
    let body_lowered = stmt_to_z3(&vc, &hir_atom.body_stmt, &mut env, Some(&solver));
    vc.check_i64_overflow.set(false);
    // P3-S2: obligation failures recorded under assert-then-assume
    // continuation surface exactly where the first aborting error used to
    // surface, so atom verdicts are unchanged while every later obligation
    // was still checked for diagnostics.
    let body_lowered = match body_lowered {
        Ok(val) => {
            // Cross-phase aggregation: when translation completed, recorded
            // obligation failures stay in the recorder instead of aborting,
            // so the ensures phase still runs and its outcomes complete the
            // diagnostics. The first recorded failure surfaces at the
            // ensures-exit drain — the atom verdict is unchanged.
            Ok(val)
        }
        Err(err) => {
            // Obligation failures recorded before a hard translation error
            // (for example the deferred division-safety discharge) happened
            // earlier in program order, so they keep surfacing first.
            let mut recorded = vc.body_obligation_failures.borrow_mut();
            if recorded.is_empty() {
                Err(err)
            } else {
                let first = recorded.remove(0);
                drop(recorded);
                Err(first)
            }
        }
    };
    let body_result = match body_lowered {
        Ok(val) => val,
        Err(e) if e.is_encoding_error() => return Err(e),
        Err(e) => {
            // Body evaluation errors (e.g., division by zero, out-of-bounds) propagate
            // before reaching the postcondition check. Write a failure report so the
            // MCP self-healing flow does not read a stale report.json from a prior run.
            let err_str = format!("{}", e);
            let (e, err_str) = if !skipped_temporal_merges.is_empty()
                && e.verdict() == Some(VerdictKind::Inconclusive)
                && z3_result_from_error_message(&err_str) == Some("resource_limit")
            {
                let e = MumeiError::verification_at(
                    format!(
                        "{} Body verification also stopped: {err_str}",
                        skipped_temporal_merges.join(" ")
                    ),
                    atom.span.clone(),
                )
                .with_verdict(VerdictKind::Inconclusive);
                let err_str = e.to_string();
                (e, err_str)
            } else {
                (e, err_str)
            };
            let mut body_extra_fields = None;
            // If this is an effect mismatch violation, save a structured report
            if err_str.contains("Effect violation: 'perform ") {
                // Extract effect name and operation from error message
                // Format: "Effect violation: 'perform Effect.op' requires [Effect] effect, ..."
                if let Some(start) = err_str.find("requires [") {
                    let after = &err_str[start + 10..];
                    if let Some(end) = after.find(']') {
                        let required_effect = &after[..end];
                        let source_op = err_str
                            .find("'perform ")
                            .and_then(|s| {
                                let rest = &err_str[s + 9..];
                                rest.find('\'').map(|e| rest[..e].to_string())
                            })
                            .unwrap_or_default();
                        let effect_names: Vec<String> =
                            atom.effects.iter().map(|e| e.name.clone()).collect();
                        let effect_report = save_effect_violation_report(
                            output_dir,
                            &atom.name,
                            &effect_names,
                            required_effect,
                            &source_op,
                            &[
                                format!("Add '{}' to the effects declaration", required_effect),
                                format!("Remove the call to 'perform {}'", source_op),
                            ],
                        );
                        body_extra_fields = Some(serde_json::json!({
                            "violation_type": effect_report["violation_type"].clone(),
                            "effect_violation": effect_report["effect_violation"].clone(),
                        }));
                    }
                }
            }
            let is_unverifiable = is_unverifiable_error_message(&err_str);
            // Determine failure type: division-by-zero and budget exceeded get their own categories
            let body_failure_type = if is_unverifiable {
                "unverifiable"
            } else if err_str.contains("division by zero") {
                FAILURE_DIVISION_BY_ZERO
            } else if err_str.contains("Termination measure violation") {
                FAILURE_TERMINATION_MEASURE_VIOLATED
            } else if err_str.contains("Effect violation: 'perform ") {
                FAILURE_EFFECT_NOT_ALLOWED
            } else if err_str.contains("Constraint budget exceeded") {
                "constraint_budget_exceeded"
            } else {
                FAILURE_PRECONDITION_VIOLATED
            };
            let counterexample = if body_failure_type == FAILURE_TERMINATION_MEASURE_VIOLATED {
                counterexample_from_error(&e)
            } else {
                None
            };
            let constraint_mappings = build_constraint_mappings_for_atom(atom, module_env);
            let semantic_fb = if is_unverifiable {
                None
            } else {
                build_semantic_feedback(
                    &constraint_mappings,
                    counterexample.as_ref(),
                    atom,
                    body_failure_type,
                    None,
                )
            };
            save_visualizer_report(
                output_dir,
                if is_unverifiable {
                    "unverifiable"
                } else {
                    "failed"
                },
                &atom.name,
                "N/A",
                "N/A",
                &err_str,
                counterexample.as_ref(),
                body_failure_type,
                semantic_fb.as_ref(),
                Some(&atom.span),
                Some(&constraint_mappings),
                None,
                None,
                Some(&diagnostics),
                body_extra_fields.as_ref(),
            );
            return Err(e);
        }
    };

    metrics.record_phase("Phase 4: body evaluation", phase_start.elapsed());

    // Termination obligations recorded while the body lowered without a
    // solver (e.g. recursive calls inside contract texts evaluated offline).
    drain_pending_termination(
        &vc,
        &solver,
        atom,
        module_env,
        &env,
        output_dir,
        &diagnostics,
    )?;

    // 4b. Taint Analysis: unverified 関数の呼び出しを検出し警告
    check_taint_propagation(atom, &hir_atom.body_stmt, &env, module_env);

    // 4c. 構造体を返す atom: `result.<field>` を返り値のフィールドへ束縛し、
    //     構造体の跨フィールド不変量を暗黙の事後条件 Invariant(result) として検証する。
    if let (Some(sdef), Some(result_fields)) = (struct_return, &result_struct_fields) {
        match struct_fields_of_value(&env, &body_result, sdef) {
            Some(body_fields) => {
                for ((field_name, result_sym), (_, body_val)) in
                    result_fields.iter().zip(&body_fields)
                {
                    let (lhs, rhs) = unify_branch_sorts(result_sym.clone(), body_val.clone())?;
                    solver.assert(&lhs._eq(&rhs));
                    // Nested-struct fields: `seed_struct_fields` pre-created
                    // `__struct_result_<field>_<leaf>` constants; without
                    // asserting them equal to the body's leaf values a read
                    // like `result.inner.a` resolves to a fresh unconstrained
                    // symbol rather than the returned value's leaf.
                    if let Some(leaf_fields) = project_struct_fields(&env, body_val) {
                        for (leaf_name, leaf_val) in leaf_fields {
                            let key = format!("__struct_result_{}_{}", field_name, leaf_name);
                            if let Some(result_leaf) = env.get(&key) {
                                let (lhs, rhs) = unify_branch_sorts(result_leaf.clone(), leaf_val)?;
                                solver.assert(&lhs._eq(&rhs));
                            }
                        }
                    }
                }
            }
            None if !sdef.invariants.is_empty() => {
                return Err(MumeiError::verification_at(
                    format!(
                        "Cannot establish struct '{}' invariants for the result of atom '{}': the returned value is not a struct literal, parameter, local binding, call result, or conditional over those",
                        sdef.name, atom.name
                    ),
                    atom.span.clone(),
                ));
            }
            None => {}
        }
        if let Err(err) = check_struct_invariants(
            &vc,
            &solver,
            sdef,
            &format!("result of atom '{}'", atom.name),
            result_fields,
            &env,
        ) {
            let err_str = format!("{}", err);
            let constraint_mappings = build_constraint_mappings_for_atom(atom, module_env);
            let semantic_fb = build_semantic_feedback(
                &constraint_mappings,
                None,
                atom,
                FAILURE_POSTCONDITION_VIOLATED,
                None,
            );
            save_visualizer_report(
                output_dir,
                "failed",
                &atom.name,
                "N/A",
                "N/A",
                &err_str,
                None,
                FAILURE_POSTCONDITION_VIOLATED,
                semantic_fb.as_ref(),
                Some(&atom.span),
                Some(&constraint_mappings),
                None,
                None,
                Some(&diagnostics),
                None,
            );
            return Err(MumeiError::verification_at(err_str, atom.span.clone()).with_help(
                format!(
                    "struct '{}' の invariant は、この型を返す atom の result に暗黙の事後条件として課されます。body の返り値が不変量を満たすか確認してください",
                    sdef.name
                ),
            ));
        }
    }

    // 5. 事後条件 (ensures)
    let phase_start = std::time::Instant::now();
    super::phase_artifacts::begin_ensures_cost();
    let mut skipped_ensures = false;
    let mut context_reachability = ContextReachability::Unknown;
    let mut ensures_outcomes = Vec::new();
    for clause in dropped_conjuncts(atom, ContractView::BodyEnsures) {
        let label =
            clause_label_for(atom, crate::parser::ClauseKind::Ensures, &clause).map(str::to_string);
        let warning = match &label {
            Some(label) => format!(
                "assumed ensures clause `{clause}` with label `{label}` is trusted and was not proved"
            ),
            None => format!("assumed ensures clause `{clause}` is trusted and was not proved"),
        };
        diagnostics.push(format!("warning: {warning}"));
        super::phase_artifacts::record_ensures_cost(|| {
            ObligationCost::unmeasured(&clause, UnmeasuredObligation::Assumed)
        });
        ensures_outcomes.push((clause, ClauseOutcome::Assumed, label));
    }
    let body_ensures = contract_view(atom, ContractView::BodyEnsures);

    // `--check-i64-overflow` treats a fixed-width scalar return type as a
    // postcondition: arithmetic may be mathematical inside the body, but the
    // value handed to callers must inhabit the declared machine integer domain.
    if check_i64_overflow {
        if let Some(type_name) = atom.return_type.as_deref() {
            let resolved = module_env.resolve_base_type(type_name);
            if let Some(domain) = datatype::scalar_int_leaf_domain(&vc, &resolved, &body_result) {
                solver.push();
                solver.assert(&domain.not());
                let holds_check = check_with_literal_lemmas(&vc, &solver);
                let unknown_reason = (holds_check == SatResult::Unknown)
                    .then(|| solver.get_reason_unknown().unwrap_or_default());
                solver.pop(1);
                if holds_check == SatResult::Sat {
                    return Err(MumeiError::verification_at(
                        format!("Return value may be outside the '{resolved}' domain."),
                        atom.span.clone(),
                    )
                    .with_help(format!(
                        "Check whether the body result stays within the '{resolved}' range"
                    ))
                    .with_verdict(VerdictKind::Rejected));
                }
                if let Some(reason) = unknown_reason {
                    return Err(MumeiError::verification_at(
                        format!("Return value domain '{resolved}' could not be decided."),
                        atom.span.clone(),
                    )
                    .with_verdict(VerdictKind::Inconclusive)
                    .with_solver_unknown_reason(reason, effective_timeout > 0));
                }
                solver.assert(&domain);
            }
        }
    }

    // A refined return type is a postcondition the callee must guarantee:
    // `atom bad() -> Pos ... { -5 }` cannot verify. Every conjunct of the
    // declared chain must hold of `result` — checked with the same
    // solver-push/assert-not/check shape as an ensures clause.
    if let Some(type_name) = atom.return_type.as_deref() {
        if module_env.get_type(type_name).is_some() {
            let chain = module_env
                .refined_chain(type_name)
                .map_err(|cycle| MumeiError::type_error_at(cycle, atom.span.clone()))?;
            for decl in chain {
                let mut local_env = env.clone();
                local_env.insert("result".to_string(), body_result.clone());
                local_env.insert(decl.operand.clone(), body_result.clone());
                let predicate_ast = parse_expression(&decl.predicate_raw);
                let Some(pred_bool) =
                    refined_predicate_to_z3(&vc, decl, &predicate_ast, &mut local_env, None)?
                        .as_bool()
                else {
                    continue;
                };
                solver.push();
                solver.assert(&pred_bool.not());
                let holds_check = check_with_literal_lemmas(&vc, &solver);
                let unknown_reason = (holds_check == SatResult::Unknown)
                    .then(|| solver.get_reason_unknown().unwrap_or_default());
                solver.pop(1);
                if holds_check == SatResult::Sat {
                    return Err(MumeiError::verification_at(
                        format!("Return type '{}' refinement is not satisfied.", decl.name),
                        atom.span.clone(),
                    )
                    .with_help(format!(
                        "body の返り値が型 '{}' の制約 `{}` を満たすか検討してください",
                        decl.name, decl.predicate_raw
                    ))
                    .with_verdict(VerdictKind::Rejected));
                }
                if let Some(reason) = unknown_reason {
                    return Err(MumeiError::verification_at(
                        format!(
                            "Return type '{}' refinement could not be decided.",
                            decl.name
                        ),
                        atom.span.clone(),
                    )
                    .with_verdict(VerdictKind::Inconclusive)
                    .with_solver_unknown_reason(reason, effective_timeout > 0));
                }
            }
        }
    }

    if body_ensures.trim() != "true" {
        if tuple_component_types(atom.return_type.as_deref()).is_none() {
            // `[e0, …]` tail or `arr` tail: ensures clauses index `result[i]`
            // through `__z3_arr_result`/`len_result` — wire them like a let.
            wire_array_slots(
                &vc,
                "result",
                tail_expr(&hir_atom.body_stmt),
                &body_result,
                &mut env,
                Some(&solver),
            )?;
            env.insert("result".to_string(), body_result.clone());
        }
        // P3-S1: keep checking the remaining ensures conjuncts after a
        // failure or unknown so diagnostics cover every clause. The first
        // error is still the one returned, so atom verdicts are unchanged.
        let mut first_ensures_error: Option<MumeiError> = None;
        let mut suppressed_ensures_refutation = false;
        // Only omit a literal true that stood alone before filtering assumptions.
        let omit_cost = is_literal_true(&atom.ensures);
        for ens_clause in split_top_level_conjunctions(&body_ensures) {
            match lower_clause_with_skip(
                &vc,
                &mut env,
                hir_atom,
                &ens_clause,
                "ensures",
                &mut diagnostics,
                Some(&solver),
            )
            .map_err(|err| {
                report_termination_error(err, atom, module_env, output_dir, &diagnostics)
            })? {
                ClauseLoweringOutcome::Trivial if !omit_cost => {
                    super::phase_artifacts::record_ensures_cost(|| {
                        ObligationCost::unmeasured(ens_clause.trim(), UnmeasuredObligation::Trivial)
                    });
                }
                ClauseLoweringOutcome::Trivial => {}
                ClauseLoweringOutcome::Skipped => {
                    skipped_ensures = true;
                    super::phase_artifacts::record_ensures_cost(|| {
                        ObligationCost::unmeasured(
                            ens_clause.trim(),
                            UnmeasuredObligation::UnsupportedClause,
                        )
                    });
                    ensures_outcomes.push((
                        ens_clause.trim().to_string(),
                        ClauseOutcome::Skipped,
                        None,
                    ));
                }
                ClauseLoweringOutcome::Lowered(ens_bool) => {
                    // Termination obligations raised while this clause lowered.
                    drain_pending_termination(
                        &vc,
                        &solver,
                        atom,
                        module_env,
                        &env,
                        output_dir,
                        &diagnostics,
                    )?;
                    vc.assert_literal_contains_lemmas(&solver);
                    solver.push();
                    solver.assert(&ens_bool.not());
                    let assertions = solver.get_assertions();
                    let (mut ensures_check, cache_hit) =
                        super::phase_artifacts::check_with_cache_status(&solver);
                    let unknown_reason = (ensures_check == SatResult::Unknown)
                        .then(|| solver.get_reason_unknown().unwrap_or_default());
                    // Reuse the primary query snapshot so retries, replay and wall time do not
                    // affect the count for the same encoded obligation.
                    if !omit_cost {
                        super::phase_artifacts::record_ensures_cost(|| {
                            ObligationCost::primary_query(
                                ens_clause.trim(),
                                assertions.len(),
                                ensures_check,
                                unknown_reason.as_deref(),
                                effective_timeout > 0,
                                cache_hit,
                            )
                        });
                    }
                    let mut ensures_retry_result = None;
                    if ensures_check == SatResult::Unknown {
                        let tracked_literals = vc.tracked_literals.borrow();
                        let retry_result =
                            crate::verification::unknown_fallback::recheck_unknown_with_smt_tactic(
                                &ctx,
                                &assertions,
                                &tracked_literals,
                                effective_timeout,
                            );
                        ensures_retry_result = Some(retry_result);
                        if retry_result == SatResult::Unsat {
                            ensures_check = SatResult::Unsat;
                        }
                    }
                    let mut spurious_candidate_help = None;
                    let mut counterexample_provenance = None;
                    let (
                        ce_a,
                        ce_b,
                        ce_value,
                        data_flow_trace,
                        reconstruction_loss,
                        validation_status,
                    ) = if ensures_check == SatResult::Sat {
                        // Extract counterexample from Z3 model
                        if let Some(model) = solver.get_model() {
                            let mut raised_counterexample = raise_atom_counterexample(
                                &model,
                                atom,
                                &pre_body_env,
                                module_env,
                                false,
                            );
                            let ce_json = raised_counterexample
                                .to_counterexample_json()
                                .as_object()
                                .cloned()
                                .unwrap_or_default();
                            let mut model_map = HashMap::new();
                            let mut model_values: HashMap<String, CexValue> = HashMap::new();
                            // `u64`-declared names decode their `BV(64)`
                            // model values as unsigned; everything else
                            // (including `i64` under `--bitvec-i64`) keeps
                            // the signed reading.
                            let mut unsigned_names: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            for param in &atom.params {
                                let Some(type_name) = param.type_name.as_deref() else {
                                    continue;
                                };
                                let base = module_env.resolve_base_type(type_name.trim());
                                if base == "u64" {
                                    unsigned_names.insert(param.name.clone());
                                } else if let Some(sdef) = module_env.get_struct(&base) {
                                    // A struct param's `u64` fields live in
                                    // env under their flattened slot keys.
                                    for field in &sdef.fields {
                                        if module_env.resolve_base_type(field.type_name.trim())
                                            == "u64"
                                        {
                                            unsigned_names.insert(format!(
                                                "__struct_{}_{}",
                                                param.name, field.name
                                            ));
                                            unsigned_names
                                                .insert(format!("{}_{}", param.name, field.name));
                                        }
                                    }
                                }
                            }
                            if atom
                                .return_type
                                .as_deref()
                                .is_some_and(|t| module_env.resolve_base_type(t.trim()) == "u64")
                            {
                                unsigned_names.insert("result".to_string());
                            }
                            for (name, var_z3) in &env {
                                let model_value =
                                    if atom.params.iter().any(|param| param.name == *name) {
                                        pre_body_env.get(name).unwrap_or(var_z3)
                                    } else {
                                        var_z3
                                    };
                                if let Some(val) = model.eval(model_value, true) {
                                    if let Some(int_value) = z3_dynamic_to_i64(&val) {
                                        model_map.insert(name.clone(), int_value);
                                    }
                                    if let Some(cex_value) = z3_dynamic_to_cex_value(
                                        &val,
                                        unsigned_names.contains(name.as_str()),
                                    ) {
                                        model_values.insert(name.clone(), cex_value);
                                    }
                                }
                            }
                            let mut loss_bindings = Vec::new();
                            for param in &atom.params {
                                if let Some(value) = pre_body_env.get(&param.name) {
                                    loss_bindings.push((
                                        param.name.clone(),
                                        param.type_name.clone(),
                                        value.clone(),
                                    ));
                                }
                            }
                            let mut length_companion_solver_names = HashSet::new();
                            let length_companions = atom
                                .params
                                .iter()
                                .filter_map(|param| {
                                    let type_name = param.type_name.as_deref()?;
                                    let lowering =
                                        length_companion_lowering(type_name, module_env)?;
                                    let value = pre_body_env.get(&array_len_key(&param.name))?;
                                    length_companion_solver_names
                                        .insert(format!("len_{}", param.name));
                                    length_companion_solver_names
                                        .insert(array_len_key(&param.name));
                                    length_companion_solver_names
                                        .insert(array_root_len_key(&param.name));
                                    Some((
                                        param.name.clone(),
                                        raise_length_companion(
                                            &model,
                                            &param.name,
                                            value,
                                            lowering,
                                        ),
                                    ))
                                })
                                .collect::<Vec<_>>();
                            if tuple_component_types(atom.return_type.as_deref()).is_none() {
                                if let Some(result) = env.get("result") {
                                    loss_bindings.push((
                                        "result".to_string(),
                                        atom.return_type.clone(),
                                        result.clone(),
                                    ));
                                }
                            }
                            let params = atom
                                .params
                                .iter()
                                .map(|param| param.name.as_str())
                                .collect::<HashSet<_>>();
                            for name in body_identifier_names(&atom.body_expr) {
                                if name == "result"
                                    || params.contains(name.as_str())
                                    || name.starts_with("__")
                                    || name.starts_with("len#")
                                {
                                    continue;
                                }
                                if let Some(value) = env.get(&name) {
                                    loss_bindings.push((name, None, value.clone()));
                                }
                            }
                            let mut loss_env = env.clone();
                            for param in &atom.params {
                                if let Some(value) = pre_body_env.get(&param.name) {
                                    loss_env.insert(param.name.clone(), value.clone());
                                    for symbol in [
                                        array_len_key(&param.name),
                                        array_root_len_key(&param.name),
                                        format!("__z3_arr_{}", param.name),
                                    ] {
                                        if let Some(value) = pre_body_env.get(&symbol) {
                                            loss_env.insert(symbol, value.clone());
                                        }
                                    }
                                    let struct_prefix = format!("__struct_{}_", param.name);
                                    let alias_prefix = format!("{}_", param.name);
                                    for (symbol, value) in &pre_body_env {
                                        if symbol.starts_with(&struct_prefix)
                                            || symbol.starts_with(&alias_prefix)
                                        {
                                            loss_env.insert(symbol.clone(), value.clone());
                                        }
                                    }
                                }
                            }
                            let raised_loss = RaisedCounterexample::from_bindings(
                                &model,
                                loss_bindings,
                                &loss_env,
                                module_env,
                            );
                            let mut raised_loss = raised_loss;
                            for (binding, mut companion) in length_companions {
                                if raised_loss
                                    .values
                                    .iter()
                                    .any(|value| value.source_name == companion.source_name)
                                {
                                    companion.source_name = format!("len({binding})");
                                }
                                raised_loss.values.push(companion);
                            }
                            raised_loss
                                .values
                                .sort_by(|left, right| left.source_name.cmp(&right.source_name));
                            raised_loss
                                .omitted_solver_symbols
                                .retain(|symbol| !length_companion_solver_names.contains(symbol));
                            for value in &raised_loss.values {
                                if !raised_counterexample
                                    .values
                                    .iter()
                                    .any(|raised| raised.source_name == value.source_name)
                                {
                                    raised_counterexample.values.push(value.clone());
                                }
                            }
                            raised_counterexample
                                .omitted_solver_symbols
                                .extend(raised_loss.omitted_solver_symbols.iter().cloned());
                            raised_counterexample
                                .omitted_solver_symbols
                                .retain(|symbol| !length_companion_solver_names.contains(symbol));
                            raised_counterexample
                                .values
                                .sort_by(|a, b| a.source_name.cmp(&b.source_name));
                            raised_counterexample.omitted_solver_symbols.sort();
                            raised_counterexample.omitted_solver_symbols.dedup();
                            counterexample_provenance =
                                Some(raised_counterexample.provenance_json());
                            let loss_values = raised_loss
                                .to_loss_json()
                                .as_object()
                                .cloned()
                                .unwrap_or_default()
                                .into_iter()
                                .collect();
                            let a_str = ce_json
                                .get(atom.params.first().map(|p| p.name.as_str()).unwrap_or(""))
                                .and_then(|v| v.as_str())
                                .unwrap_or("N/A")
                                .to_string();
                            let b_str = ce_json
                                .get(atom.params.get(1).map(|p| p.name.as_str()).unwrap_or(""))
                                .and_then(|v| v.as_str())
                                .unwrap_or("N/A")
                                .to_string();
                            let ce_val = if ce_json.is_empty() {
                                None
                            } else {
                                Some(serde_json::Value::Object(ce_json))
                            };
                            let data_flow_trace =
                                build_data_flow_trace(atom, &model_map, module_env, hir_atom);
                            let reconstruction_loss =
                                Some(ReconstructionLoss::from_counter_example(
                                    atom.ensures.clone(),
                                    loss_values,
                                ));
                            let mut validation_status = None;
                            if enable_spurious_detection {
                                let validation = validate_counterexample(
                                    atom,
                                    &hir_atom.body_stmt,
                                    &model_values,
                                    module_env,
                                );
                                validation_status = Some(validation.validation_status.clone());
                                if validation.validation_status == "spurious_candidate" {
                                    let symbols = validation
                                        .symbol_provenance
                                        .iter()
                                        .map(|symbol| {
                                            format!("{} ({})", symbol.symbol_name, symbol.source)
                                        })
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    let help = if symbols.is_empty() {
                                        format!(
                                        "Counterexample replay mismatch: {}. Consider escalating to Lean or checking the Z3 translation.",
                                        validation.failed_constraints.join("; ")
                                    )
                                    } else {
                                        format!(
                                        "Counterexample depends on uninterpreted symbols: {}. Consider escalating to Lean or expanding the symbol.",
                                        symbols
                                    )
                                    };
                                    spurious_candidate_help = Some(help);
                                }
                            }
                            (
                                a_str,
                                b_str,
                                ce_val,
                                data_flow_trace,
                                reconstruction_loss,
                                validation_status,
                            )
                        } else {
                            ("N/A".to_string(), "N/A".to_string(), None, None, None, None)
                        }
                    } else {
                        ("N/A".to_string(), "N/A".to_string(), None, None, None, None)
                    };
                    if ensures_check == SatResult::Sat {
                        context_reachability = ContextReachability::Reachable;
                    }
                    let holds_check = if ensures_check == SatResult::Sat {
                        solver.pop(1);
                        solver.push();
                        solver.assert(&ens_bool);
                        let holds_check = check_with_literal_lemmas(&vc, &solver);
                        solver.pop(1);
                        Some(holds_check)
                    } else {
                        solver.pop(1);
                        None
                    };
                    let mut clause_outcome =
                        classify_vc_outcome(context_reachability, ensures_check, holds_check);
                    if spurious_candidate_help.is_some() {
                        clause_outcome = ClauseOutcome::Unknown;
                    }
                    ensures_outcomes.push((ens_clause.trim().to_string(), clause_outcome, None));
                    let outcome_summary =
                        ensures_outcome_summary(context_reachability, &ensures_outcomes);
                    if ensures_check == SatResult::Sat {
                        if let Some(help) = spurious_candidate_help {
                            if first_ensures_error.is_none() {
                                first_ensures_error = Some(
                                    MumeiError::verification_at(
                                        format!(
                                            "Spurious counterexample detected for atom '{}'. Spurious counterexample candidate for atom '{}'",
                                            atom.name, atom.name
                                        ),
                                        atom.span.clone(),
                                    )
                                    .with_help(help)
                                    .with_counterexample_provenance(
                                        ce_value.clone(),
                                        counterexample_provenance.clone(),
                                    )
                                    .with_verdict(VerdictKind::Inconclusive),
                                );
                            }
                            continue;
                        }
                        let constraint_mappings =
                            build_constraint_mappings_for_atom(atom, module_env);
                        let mut semantic_fb = build_semantic_feedback(
                            &constraint_mappings,
                            ce_value.as_ref(),
                            atom,
                            FAILURE_POSTCONDITION_VIOLATED,
                            None,
                        );
                        if let Some(feedback) = &mut semantic_fb {
                            if let Some(loss) = reconstruction_loss {
                                feedback["reconstruction_loss"] = json!(loss);
                            }
                            if let Some(status) = validation_status.as_ref() {
                                feedback["counterexample_validation_status"] = json!(status);
                            }
                        }
                        let loss_vector = if reconstruction_loss_output_enabled() {
                            let candidate = build_loss_vector(
                                atom,
                                FAILURE_POSTCONDITION_VIOLATED,
                                ce_value.as_ref(),
                                &atom.span,
                            );
                            (!is_reconstruction_loss_empty(&candidate)).then_some(candidate)
                        } else {
                            None
                        };
                        let failure_reason = match clause_outcome {
                            ClauseOutcome::AlwaysFalse => "Postcondition violated. The postcondition is false for every input that satisfies requires (the specification or the body is likely wrong).".to_string(),
                            ClauseOutcome::FailsOnSomeInputs => "Postcondition violated. The postcondition holds for some inputs but not all.".to_string(),
                            _ => "Postcondition violated.".to_string(),
                        };
                        let failed_clause = ens_clause.trim();
                        let failed_clause_label = clause_label_for(
                            atom,
                            crate::parser::ClauseKind::Ensures,
                            failed_clause,
                        );
                        let mut extra_report_fields = outcome_summary.clone();
                        extra_report_fields["failed_clause"] = json!(failed_clause);
                        if let Some(label) = failed_clause_label {
                            extra_report_fields["failed_clause_label"] = json!(label);
                        }
                        if ce_value.is_some() {
                            extra_report_fields["counterexample_fidelity"] =
                                json!(raised_counterexample_fidelity(
                                    phase_contract(ENSURES_PHASE)
                                        .expect("ensures phase is declared"),
                                    validation_status.as_deref(),
                                    counterexample_provenance
                                        .as_ref()
                                        .and_then(|provenance| provenance.get("complete"))
                                        .and_then(serde_json::Value::as_bool)
                                        .unwrap_or(false),
                                ));
                            if let Some(provenance) = counterexample_provenance.clone() {
                                extra_report_fields["counterexample_provenance"] = provenance;
                            }
                        }
                        let prior_inconclusive =
                            first_ensures_error.as_ref().is_some_and(|first| {
                                first.verdict() == Some(VerdictKind::Inconclusive)
                            });
                        let replaces_inconclusive =
                            prior_inconclusive && super::resource_limit::report().is_some();
                        if !prior_inconclusive || replaces_inconclusive {
                            save_visualizer_report(
                                output_dir,
                                "failed",
                                &atom.name,
                                &ce_a,
                                &ce_b,
                                &failure_reason,
                                ce_value.as_ref(),
                                FAILURE_POSTCONDITION_VIOLATED,
                                semantic_fb.as_ref(),
                                Some(&atom.span),
                                Some(&constraint_mappings),
                                data_flow_trace.as_ref(),
                                loss_vector.as_ref(),
                                Some(&diagnostics),
                                Some(&extra_report_fields),
                            );
                        } else {
                            suppressed_ensures_refutation = true;
                        }
                        metrics.record_phase(
                            "Phase 5: ensures verification (failed)",
                            phase_start.elapsed(),
                        );
                        metrics.total_constraints = constraint_count_cell.get();
                        metrics.print_summary();
                        // Feature 3d: Add related spans for constraint definition locations
                        let mut help =
                            "ensures の条件を確認してください。body の返り値が事後条件を満たすか検討してください"
                                .to_string();
                        match clause_outcome {
                            ClauseOutcome::AlwaysFalse => help.push_str(
                                "\nThe postcondition is false for every input that satisfies requires (the specification or the body is likely wrong).",
                            ),
                            ClauseOutcome::FailsOnSomeInputs => {
                                help.push_str(
                                    "\nThe postcondition holds for some inputs but not all.",
                                );
                            }
                            _ => {}
                        }
                        if let Some(label) = failed_clause_label {
                            help.push_str(&format!(
                                "\nviolated ensures clause {}: {}",
                                json!(label),
                                failed_clause
                            ));
                        }
                        let mut err = MumeiError::verification_at(
                            "Postcondition (ensures) is not satisfied.",
                            atom.span.clone(),
                        )
                        .with_help(help)
                        .with_counterexample_provenance(
                            ce_value.clone(),
                            counterexample_provenance.clone(),
                        )
                        .with_verdict(VerdictKind::Rejected);
                        for mapping in &constraint_mappings {
                            if mapping.span.line > 0 {
                                let related_src_span = span_to_source_span("", &mapping.span);
                                err = err.with_related(
                                    related_src_span,
                                    format!("constraint on '{}' defined here", mapping.param_name),
                                    miette::NamedSource::new(
                                        if mapping.span.file.is_empty() {
                                            "<unknown>"
                                        } else {
                                            &mapping.span.file
                                        },
                                        String::new(),
                                    ),
                                    format!("type constraint: {}", mapping.predicate_raw),
                                    mapping.span.clone(),
                                );
                            }
                        }
                        if first_ensures_error.is_none() || replaces_inconclusive {
                            first_ensures_error = Some(err);
                        }
                        continue;
                    }
                    if ensures_check == SatResult::Unknown {
                        let property_based_help = property_based_config
                            .map(|config| {
                                run_property_based_test_with_mode(
                                    atom,
                                    module_env,
                                    config,
                                    bitvec_i64_global,
                                )
                            })
                            .and_then(property_based_help);
                        metrics.record_phase(
                            "Phase 5: ensures verification (unknown)",
                            phase_start.elapsed(),
                        );
                        metrics.total_constraints = constraint_count_cell.get();
                        metrics.print_summary();
                        let message = if nlsat_first {
                            nlsat_first_unknown_message(&solver, "while checking the postcondition")
                        } else {
                            "Z3 returned unknown while checking the postcondition.".to_string()
                        };
                        let message = append_unknown_fallback_note(message, ensures_retry_result);
                        let mut err = MumeiError::verification_at(message, atom.span.clone())
                            .with_verdict(VerdictKind::Inconclusive)
                            .with_solver_unknown_reason(
                                unknown_reason.unwrap_or_default(),
                                effective_timeout > 0,
                            );
                        if let Some(help) = property_based_help {
                            err = err.with_help(help);
                        }
                        if first_ensures_error.is_none() {
                            first_ensures_error = Some(err);
                        }
                        continue;
                    }
                }
            }
        }
        let mut recorded_after_ensures = vc.body_obligation_failures.borrow_mut();
        if !recorded_after_ensures.is_empty() {
            let mut first = recorded_after_ensures.remove(0);
            if !recorded_after_ensures.is_empty() {
                first = first.with_help(format!(
                    "{} additional body obligation(s) failed or remained undecided after this one; earlier obligations were assumed for conditional checking",
                    recorded_after_ensures.len()
                ));
            }
            drop(recorded_after_ensures);
            let reason = format!("{}", first);
            save_visualizer_report(
                output_dir,
                "failed",
                &atom.name,
                "N/A",
                "N/A",
                &reason,
                None,
                "body_obligation",
                None,
                Some(&atom.span),
                None,
                None,
                None,
                Some(&diagnostics),
                Some(&ensures_outcome_summary(
                    context_reachability,
                    &ensures_outcomes,
                )),
            );
            return Err(first);
        }
        drop(recorded_after_ensures);
        if let Some(err) = first_ensures_error {
            if suppressed_ensures_refutation {
                let mut fields = ensures_outcome_summary(context_reachability, &ensures_outcomes);
                let outcome_class = err.solver_unknown_reason().map_or(
                    OutcomeClass::Unknown,
                    |(reason, timeout_configured)| {
                        if !reason.is_empty() {
                            fields["raw_reason"] = json!(reason);
                        }
                        classify_outcome(OutcomeEvidence::SolverUnknown {
                            reason,
                            timeout_configured,
                        })
                    },
                );
                fields["outcome_class"] = json!(outcome_class);
                save_visualizer_report(
                    output_dir,
                    "inconclusive",
                    &atom.name,
                    "N/A",
                    "N/A",
                    &err.to_string(),
                    None,
                    "",
                    None,
                    Some(&atom.span),
                    None,
                    None,
                    None,
                    Some(&diagnostics),
                    Some(&fields),
                );
            }
            return Err(err);
        }
        if skipped_ensures {
            metrics.record_phase(
                "Phase 5: ensures verification (unverifiable)",
                phase_start.elapsed(),
            );
            metrics.total_constraints = constraint_count_cell.get();
            metrics.print_summary();
            save_visualizer_report(
                output_dir,
                "unverifiable",
                &atom.name,
                "N/A",
                "N/A",
                "Skipped unsupported Z3 clause(s) in ensures.",
                None,
                "unverifiable",
                None,
                Some(&atom.span),
                None,
                None,
                None,
                Some(&diagnostics),
                Some(&ensures_outcome_summary(
                    context_reachability,
                    &ensures_outcomes,
                )),
            );
            return Err(
                MumeiError::verification_at(UNVERIFIABLE_ERROR_PREFIX, atom.span.clone())
                    .with_help(diagnostics.join("\n")),
            );
        }
        env.remove("result");
    }

    // 5b. 線形性チェック: consume 対象パラメータの検証
    // body 実行後、consume 宣言されたパラメータが正しく消費されていることを確認。
    // LinearityCtx に蓄積された違反（二重解放・Use-After-Free）があればエラー。
    if atom.has_consumed_params() {
        // consume 対象パラメータを消費済みとしてマーク
        for param_name in &atom.consumed_names() {
            // body が既に所有権を移転済みの場合（例: 別の消費 callee への転送）は
            // 再マークすると正当な移転を二重解放と誤判定するためスキップする。
            // 借用中のまま残ったパラメータは依然として consume() が違反を記録する。
            let already_consumed = linearity_ctx_cell.borrow().is_consumed(param_name);
            if !already_consumed {
                if let Err(e) = linearity_ctx_cell.borrow_mut().consume(param_name) {
                    return Err(MumeiError::verification_at(
                        format!("Linearity violation in atom '{}': {}", atom.name, e),
                        atom.span.clone(),
                    ));
                }
            }

            // Z3 上で is_alive を false に更新（消費後のアクセスを禁止）
            let alive_name = format!("__alive_{}", param_name);
            let alive_false = Bool::from_bool(&ctx, false);
            env.insert(alive_name, alive_false.into());
        }

        // 蓄積された違反をチェック
        let lctx_guard = linearity_ctx_cell.borrow();
        if lctx_guard.has_violations() {
            let violations_list = lctx_guard.get_violations();
            let violations = violations_list.join("\n  ");
            let linearity_fb = build_linearity_feedback(&atom.name, violations_list, &atom.span);
            save_visualizer_report(
                output_dir,
                "failed",
                &atom.name,
                "N/A",
                "N/A",
                &format!("Linearity violations in atom '{}'", atom.name),
                None,
                FAILURE_LINEARITY_VIOLATED,
                Some(&linearity_fb),
                Some(&atom.span),
                None,
                None,
                None,
                Some(&diagnostics),
                None,
            );
            return Err(MumeiError::verification_at(
                format!(
                    "Linearity violations in atom '{}':\n  {}",
                    atom.name, violations
                ),
                atom.span.clone(),
            ));
        }
    }

    metrics.record_phase("Phase 5: ensures verification", phase_start.elapsed());

    // Recorded obligation failures must surface before the deferred
    // discharges and the final consistency check: an unconditional-looking
    // contradiction there would hide the real (earlier) obligation failure.
    let mut recorded_before_consistency = vc.body_obligation_failures.borrow_mut();
    if !recorded_before_consistency.is_empty() {
        let first = recorded_before_consistency.remove(0);
        drop(recorded_before_consistency);
        let reason = format!("{}", first);
        save_visualizer_report(
            output_dir,
            "failed",
            &atom.name,
            "N/A",
            "N/A",
            &reason,
            None,
            "body_obligation",
            None,
            Some(&atom.span),
            None,
            None,
            None,
            Some(&diagnostics),
            Some(&ensures_outcome_summary(
                context_reachability,
                &ensures_outcomes,
            )),
        );
        return Err(first);
    }
    drop(recorded_before_consistency);

    // Shift amounts that appeared in clauses lowered without a solver
    // (`requires`, `ensures`, invariants) are range-checked here, against the
    // solver that already carries the preconditions.
    discharge_bv_shift_obligations(&vc, &solver)?;
    discharge_bv_div_obligations(&vc, &solver)?;
    discharge_i64_overflow_obligations(&vc, &solver)?;

    let z3_check_start = std::time::Instant::now();
    let profiler_final_check_start = profiler_checkpoint(&vc);
    let assertions = solver.get_assertions();
    let mut final_check = crate::verification::phase_artifacts::check_uncached(&solver);
    let unknown_reason = (final_check == SatResult::Unknown)
        .then(|| solver.get_reason_unknown().unwrap_or_default());
    let mut final_retry_result = None;
    if final_check == SatResult::Unknown {
        let tracked_literals = vc.tracked_literals.borrow();
        let retry_result = crate::verification::unknown_fallback::recheck_unknown_with_smt_tactic(
            &ctx,
            &assertions,
            &tracked_literals,
            effective_timeout,
        );
        final_retry_result = Some(retry_result);
        if retry_result == SatResult::Sat {
            final_check = SatResult::Sat;
        }
    }
    profile_solver_check(&vc, profiler_final_check_start);
    context_reachability = match final_check {
        SatResult::Sat => ContextReachability::Reachable,
        SatResult::Unsat => ContextReachability::Unreachable,
        SatResult::Unknown => ContextReachability::Unknown,
    };
    if final_check == SatResult::Unsat {
        for (_, outcome, _) in &mut ensures_outcomes {
            if *outcome == ClauseOutcome::Proved {
                *outcome = ClauseOutcome::Vacuous;
            }
        }
        diagnostics.push(format!(
            "vacuous verification context in atom `{}`: requires and body constraints are unsatisfiable together, so every ensures clause would hold vacuously",
            atom.name
        ));
        let unsat_core = solver.get_unsat_core();
        let core_labels: Vec<String> = unsat_core
            .iter()
            .map(|b| normalize_tracking_label(&b.decl().name()))
            .collect();
        let minimal_core = extract_minimal_unsat_core(&solver, &core_labels, &ctx);

        let structured_labels: Vec<StructuredLabel> = core_labels
            .iter()
            .filter_map(|label| parse_tracking_label(label))
            .collect();

        let conflicting_constraints: Vec<String> = structured_labels
            .iter()
            .map(|sl| sl.description.clone())
            .collect();

        let contradiction_fb = build_contradiction_feedback(
            &atom.name,
            &conflicting_constraints,
            &core_labels,
            &structured_labels,
            Some(&minimal_core),
        );

        save_visualizer_report(
            output_dir,
            "failed",
            &atom.name,
            "N/A",
            "N/A",
            "Logic contradiction.",
            None,
            FAILURE_INVARIANT_VIOLATED,
            Some(&contradiction_fb),
            Some(&atom.span),
            None,
            None,
            None,
            Some(&diagnostics),
            Some(&ensures_outcome_summary(
                context_reachability,
                &ensures_outcomes,
            )),
        );

        let constraint_summary = if conflicting_constraints.is_empty() {
            "Contradiction found.".to_string()
        } else {
            format!(
                "Contradiction found. Conflicting constraints: [{}]",
                conflicting_constraints.join(", ")
            )
        };

        metrics.z3_check_time = z3_check_start.elapsed();
        metrics.total_constraints = constraint_count_cell.get();
        metrics.record_phase(
            "Phase 6: final Z3 check (contradiction)",
            z3_check_start.elapsed(),
        );
        metrics.print_summary();
        let mut err = MumeiError::verification_at(constraint_summary, atom.span.clone());
        if context_reachability == ContextReachability::Unreachable {
            err = err.with_help(
                "The verification context is vacuous: requires and body constraints are unsatisfiable together, so every ensures clause would hold vacuously.",
            );
        }
        return Err(err);
    }
    if final_check == SatResult::Unknown {
        let heatmap = profiler_cell
            .borrow()
            .build_heatmap(&atom.name, "z3_unknown");
        let heatmap_path = output_dir.join(format!("{}_heatmap.json", atom.name));
        if let Ok(heatmap_json) = serde_json::to_string_pretty(&heatmap) {
            let _ = std::fs::create_dir_all(output_dir);
            let _ = std::fs::write(&heatmap_path, heatmap_json);
        }
        let property_based_help = property_based_config
            .map(|config| {
                run_property_based_test_with_mode(atom, module_env, config, bitvec_i64_global)
            })
            .and_then(property_based_help);
        let heatmap_hint = format!(
            "Z3 resource heatmap: {} constraints consumed {} rlimit units. Top consumers: {}",
            heatmap.constraints.len(),
            heatmap.total_rlimit,
            profiler::top_consumers_summary(&heatmap.constraints, 3)
        );
        metrics.z3_check_time = z3_check_start.elapsed();
        metrics.total_constraints = constraint_count_cell.get();
        metrics.record_phase(
            "Phase 6: final Z3 check (unknown)",
            z3_check_start.elapsed(),
        );
        metrics.print_summary();
        let message = if nlsat_first {
            nlsat_first_unknown_message(&solver, "during the final consistency check")
        } else {
            "Z3 returned unknown during the final consistency check.".to_string()
        };
        let message = append_unknown_fallback_note(message, final_retry_result);
        let mut err = MumeiError::verification_at(message, atom.span.clone())
            .with_verdict(VerdictKind::Inconclusive)
            .with_solver_unknown_reason(unknown_reason.unwrap_or_default(), effective_timeout > 0);
        if let Some(help) = property_based_help {
            err = err.with_help(help);
        }
        err = err.with_help(heatmap_hint);
        return Err(err);
    }

    metrics.z3_check_time = z3_check_start.elapsed();
    metrics.total_constraints = constraint_count_cell.get();
    metrics.record_phase("Phase 6: final Z3 check", z3_check_start.elapsed());

    let cover_phase_start = std::time::Instant::now();
    let mut cover_results = Vec::with_capacity(atom.covers.len());
    let mut cover_failure = None;
    let mut cover_unknown = None;
    if !atom.covers.is_empty() {
        if tuple_component_types(atom.return_type.as_deref()).is_none() {
            wire_array_slots(
                &vc,
                "result",
                tail_expr(&hir_atom.body_stmt),
                &body_result,
                &mut env,
                Some(&solver),
            )?;
            env.insert("result".to_string(), body_result.clone());
        }

        for cover in &atom.covers {
            let cover_name = cover.label.as_deref().unwrap_or(&cover.clause);
            if tuple_component_types(atom.return_type.as_deref()).is_some()
                && super::loop_detector::expression_ast_references_identifier(
                    &parse_expression(&cover.clause),
                    "result",
                )
            {
                push_skip_warning(
                    &mut diagnostics,
                    unsupported_clause_warning(
                        "cover",
                        &cover.clause,
                        &"tuple result components are not linked to the body",
                    ),
                );
                cover_results.push(json!({
                    "clause": cover.clause,
                    "label": cover.label,
                    "status": "unknown",
                    "witness": serde_json::Value::Null,
                }));
                continue;
            }

            if !vc.bitvec_i64 && expr_has_bitwise_op(&parse_expression(&cover.clause)) {
                push_skip_warning(&mut diagnostics, unsupported_clause_warning(
                    "cover", &cover.clause, &"bitwise operators require bit-vector encoding; add `semantics: bitvec;` to check it",
                ));
                cover_results.push(json!({
                    "clause": cover.clause,
                    "label": cover.label,
                    "status": "unknown",
                    "witness": serde_json::Value::Null,
                }));
                continue;
            }

            vc.cover_obligations = Some(std::cell::RefCell::new(Vec::new()));
            solver.push();
            let mut check_env = pre_body_env.clone();
            let mut check_requires_skipped = false;
            for mode in atom.clause_modes.iter().filter(|mode| {
                mode.kind == crate::parser::ClauseKind::Requires
                    && mode.mode == crate::parser::ClauseTrustMode::Check
            }) {
                match lower_clause_with_skip(
                    &vc,
                    &mut check_env,
                    hir_atom,
                    &mode.clause,
                    "requires",
                    &mut diagnostics,
                    Some(&solver),
                ) {
                    Ok(ClauseLoweringOutcome::Trivial) => {}
                    Ok(ClauseLoweringOutcome::Lowered(req_bool)) => solver.assert(&req_bool),
                    Ok(ClauseLoweringOutcome::Skipped) => {
                        check_requires_skipped = true;
                        break;
                    }
                    Err(err) => {
                        push_skip_warning(
                            &mut diagnostics,
                            unsupported_clause_warning("requires check", &mode.clause, &err),
                        );
                        check_requires_skipped = true;
                        break;
                    }
                }
            }
            if check_requires_skipped {
                vc.cover_obligations.take();
                diagnostics.push(format!(
                    "warning: reachability of cover clause {cover_name:?} is unknown because a `requires check` clause could not be lowered"
                ));
                cover_results.push(json!({
                    "clause": cover.clause,
                    "label": cover.label,
                    "status": "unknown",
                    "witness": serde_json::Value::Null,
                }));
                solver.pop(1);
                continue;
            }
            let lowered_cover = lower_clause_with_skip(
                &vc,
                &mut env,
                hir_atom,
                &cover.clause,
                "cover",
                &mut diagnostics,
                Some(&solver),
            );
            let cover_obligations = vc
                .cover_obligations
                .take()
                .expect("cover obligation collection is active")
                .into_inner();
            let lowered_cover = match lowered_cover {
                Ok(lowered_cover) => lowered_cover,
                Err(err) => {
                    solver.pop(1);
                    return Err(err);
                }
            };
            let cover_bool = match lowered_cover {
                ClauseLoweringOutcome::Trivial => Bool::from_bool(&ctx, true),
                ClauseLoweringOutcome::Skipped => {
                    diagnostics.push(format!(
                        "warning: reachability of cover clause {cover_name:?} is unknown because it could not be lowered"
                    ));
                    cover_results.push(json!({
                        "clause": cover.clause,
                        "label": cover.label,
                        "status": "unknown",
                        "witness": serde_json::Value::Null,
                    }));
                    solver.pop(1);
                    continue;
                }
                ClauseLoweringOutcome::Lowered(cover_bool) => cover_bool,
            };

            solver.assert(&cover_bool);
            for obligation in &cover_obligations {
                solver.assert(obligation);
            }
            let cover_check = check_with_literal_lemmas(&vc, &solver);
            let cover_unknown_reason = (cover_check == SatResult::Unknown)
                .then(|| solver.get_reason_unknown().unwrap_or_default());
            let raised_witness = if cover_check == SatResult::Sat {
                solver.get_model().map(|model| {
                    let mut witness_env = pre_body_env.clone();
                    if tuple_component_types(atom.return_type.as_deref()).is_none() {
                        if let Some(result) = env.get("result") {
                            witness_env.insert("result".to_string(), result.clone());
                            for (name, value) in &env {
                                if name.starts_with("__struct_result_")
                                    || name.starts_with("result_")
                                    || name == &array_len_key("result")
                                    || name.starts_with("__z3_arr_result")
                                {
                                    witness_env.insert(name.clone(), value.clone());
                                }
                            }
                        }
                    }
                    let raised = raise_atom_counterexample(
                        &model,
                        atom,
                        &witness_env,
                        module_env,
                        tuple_component_types(atom.return_type.as_deref()).is_none(),
                    );
                    (raised.to_counterexample_json(), raised.provenance_json())
                })
            } else {
                None
            };
            solver.pop(1);

            match cover_check {
                SatResult::Sat => {
                    let mut result = json!({
                        "clause": cover.clause,
                        "label": cover.label,
                        "status": "covered",
                        "witness": raised_witness.as_ref().map(|(witness, _)| witness.clone())
                            .unwrap_or(serde_json::Value::Null),
                    });
                    if let Some((_, provenance)) = raised_witness {
                        result["witness_provenance"] = provenance;
                    }
                    cover_results.push(result);
                }
                SatResult::Unsat => {
                    let reason = format!(
                        "cover \"{cover_name}\" is unreachable: no execution satisfying requires reaches a state where {} holds",
                        cover.clause
                    );
                    cover_failure = Some(reason);
                    break;
                }
                SatResult::Unknown => {
                    let message = format!("{COVER_SOLVER_UNKNOWN_MESSAGE} {cover_name:?}");
                    diagnostics.push(format!("warning: {message}"));
                    cover_unknown.get_or_insert_with(|| {
                        MumeiError::verification_at(message, atom.span.clone())
                            .with_verdict(VerdictKind::Inconclusive)
                            .with_solver_unknown_reason(
                                cover_unknown_reason.unwrap_or_default(),
                                effective_timeout > 0,
                            )
                    });
                    cover_results.push(json!({
                        "clause": cover.clause,
                        "label": cover.label,
                        "status": "unknown",
                        "solver_result": "unknown",
                        "witness": serde_json::Value::Null,
                    }));
                }
            }
        }
    }
    metrics.record_phase(COVER_PHASE, cover_phase_start.elapsed());
    metrics.total_constraints = constraint_count_cell.get();

    if let Some(reason) = cover_failure {
        metrics.print_summary();
        save_visualizer_report(
            output_dir,
            "failed",
            &atom.name,
            "N/A",
            "N/A",
            &reason,
            None,
            "cover_unreachable",
            None,
            Some(&atom.span),
            None,
            None,
            None,
            Some(&diagnostics),
            Some(&ensures_outcome_summary(
                context_reachability,
                &ensures_outcomes,
            )),
        );
        return Err(MumeiError::verification_at(reason, atom.span.clone()));
    }

    // Obligation failures recorded while lowering ensures or cover
    // expressions must still surface; a recorded failure can never verify.
    let mut recorded = vc.body_obligation_failures.borrow_mut();
    if !recorded.is_empty() {
        let first = recorded.remove(0);
        drop(recorded);
        return Err(first);
    }
    drop(recorded);
    // Print metrics summary (always for now; future: gate behind --verbose)
    metrics.print_summary();

    let mut extra_fields = ensures_outcome_summary(context_reachability, &ensures_outcomes);
    if !atom.covers.is_empty() {
        extra_fields["cover_results"] = json!(cover_results);
    }
    let skipped_clauses = diagnostics
        .iter()
        .any(|entry| entry.starts_with(SKIPPED_CLAUSE_PREFIX));
    let temporal_merge_error = (!skipped_temporal_merges.is_empty()).then(|| {
        MumeiError::verification_at(skipped_temporal_merges.join(" "), atom.span.clone())
            .with_verdict(VerdictKind::Inconclusive)
    });
    let temporal_state_limit_error = (!skipped_temporal_state_limits.is_empty()).then(|| {
        MumeiError::verification_at(skipped_temporal_state_limits.join(" "), atom.span.clone())
            .with_verdict(VerdictKind::Inconclusive)
    });
    let (status, reason, failure_type) = if skipped_clauses {
        (
            "unverifiable",
            UNVERIFIABLE_ERROR_PREFIX.to_string(),
            "unverifiable",
        )
    } else if let Some(err) = &cover_unknown {
        ("inconclusive", err.to_string(), COVER_SOLVER_UNKNOWN)
    } else if let Some(err) = &temporal_merge_error {
        (
            "inconclusive",
            err.to_string(),
            "constraint_budget_exceeded",
        )
    } else if let Some(err) = &temporal_state_limit_error {
        (
            "inconclusive",
            err.to_string(),
            TEMPORAL_STATE_LIMIT_EXCEEDED,
        )
    } else {
        ("success", "Verified safe.".to_string(), "")
    };
    save_visualizer_report(
        output_dir,
        status,
        &atom.name,
        "N/A",
        "N/A",
        &reason,
        None,
        failure_type,
        None,
        Some(&atom.span),
        None,
        None,
        None,
        Some(&diagnostics),
        Some(&extra_fields),
    );
    if skipped_clauses {
        return Err(
            MumeiError::verification_at(UNVERIFIABLE_ERROR_PREFIX, atom.span.clone())
                .with_help(diagnostics.join("\n")),
        );
    }
    if let Some(err) = cover_unknown
        .or(temporal_merge_error)
        .or(temporal_state_limit_error)
    {
        return Err(err);
    }
    let inferred_invariants = inferred_invariants_cell.borrow().clone();
    Ok((inferred_invariants, cover_results, assurance_metadata))
}

fn reject_resource_state_shadowing(
    atom: &Atom,
    body: &Stmt,
    module_env: &ModuleEnv,
) -> MumeiResult<()> {
    let resources: std::collections::HashSet<&str> = module_env
        .resources
        .values()
        .filter(|resource| !resource.state.is_empty())
        .map(|resource| resource.name.as_str())
        .collect();
    let check = |name: &str| {
        if resources.contains(name) {
            Err(MumeiError::verification(format!(
                "identifier '{name}' shadows resource '{name}' with shared state"
            )))
        } else {
            Ok(())
        }
    };
    for param in &atom.params {
        check(&param.name)?;
    }
    fn walk(stmt: &Stmt, check: &impl Fn(&str) -> MumeiResult<()>) -> MumeiResult<()> {
        match stmt {
            Stmt::Let { var, .. } => check(var)?,
            Stmt::Block(items, ..)
            | Stmt::TaskGroup {
                children: items, ..
            } => {
                for item in items {
                    walk(item, check)?;
                }
            }
            Stmt::While { body, .. } | Stmt::Acquire { body, .. } | Stmt::Task { body, .. } => {
                walk(body, check)?
            }
            _ => {}
        }
        Ok(())
    }
    walk(body, &check)
}

fn check_resource_initial_state<'a>(
    vc: &VCtx<'a>,
    env: &mut Env<'a>,
    solver: &Solver<'a>,
) -> MumeiResult<()> {
    for (resource_name, resource) in &vc.module_env.resources {
        let Some(invariant) = resource.invariant.as_ref() else {
            continue;
        };
        let keys: Vec<String> = resource
            .state
            .iter()
            .map(|field| format!("{resource_name}.{}", field.name))
            .collect();
        for field in &resource.state {
            let value: Dynamic = match field.ty.as_str() {
                "bool" => Bool::from_bool(vc.ctx, false).into(),
                "i64" if vc.bitvec_i64 => BV::from_i64(vc.ctx, 0, 64).into(),
                "i64" => Int::from_i64(vc.ctx, 0).into(),
                "f64" if vc.ieee754_f64 => Float::from_f64(vc.ctx, 0.0).into(),
                "f64" => Real::from_real(vc.ctx, 0, 1).into(),
                _ => continue,
            };
            env.insert(format!("{resource_name}.{}", field.name), value);
        }
        let check = (|| {
            let inv =
                crate::verification::translator::z3_types::with_array_shared_markers_restored(
                    env,
                    |env| expr_to_z3(vc, invariant, env, Some(solver)),
                )?
                .as_bool()
                .ok_or_else(|| MumeiError::type_error("resource invariant must be boolean"))?;
            solver.push();
            solver.assert(&inv.not());
            let result = match check_with_literal_lemmas(vc, solver) {
                SatResult::Unsat => Ok(()),
                SatResult::Sat => Err(MumeiError::verification(format!(
                    "resource '{resource_name}' invariant does not hold for the initial state (all fields zero): {}",
                    crate::verification::support::expr_to_source_string(invariant)
                ))),
                SatResult::Unknown => Err(MumeiError::verification(format!(
                    "resource '{resource_name}' invariant does not hold for the initial state (all fields zero): {}",
                    crate::verification::support::expr_to_source_string(invariant)
                ))),
            };
            solver.pop(1);
            result
        })();
        for key in keys {
            env.remove(&key);
        }
        check?;
    }
    Ok(())
}

/// Collect variable names referenced in a clause expression that are bound
/// neither by the allowed set (params, `result`, literals, type/atom names)
/// nor by an inner binder (`forall`/`exists`/`sum`-style quantifier variables,
/// match-arm patterns, lambda params, clause-local `let`s).
fn check_clause_names(atom: &Atom, module_env: &ModuleEnv) -> MumeiResult<()> {
    for (name, source, binder) in [
        ("requires", atom.requires.as_str(), None),
        ("ensures", atom.ensures.as_str(), Some("result")),
        ("invariant", atom.invariant.as_deref().unwrap_or(""), None),
    ]
    .into_iter()
    .chain(atom.forall_constraints.iter().flat_map(|q| {
        [
            ("forall bound", q.start.as_str(), None),
            ("forall bound", q.end.as_str(), None),
            (
                "forall condition",
                q.condition.as_str(),
                Some(q.var.as_str()),
            ),
        ]
    })) {
        if source.trim().is_empty() || source.trim() == "true" {
            continue;
        }
        let expr = parse_expression(source);
        let bad = clause_unbound_names(&expr, atom, module_env, binder);
        if !bad.is_empty() {
            return Err(MumeiError::encoding_error(
                format!("unresolved name(s) in {name}: {}", bad.join(", ")),
                atom.span.clone(),
            ));
        }
    }
    Ok(())
}

fn clause_unbound_names(
    expr: &crate::parser::Expr,
    atom: &crate::parser::Atom,
    module_env: &crate::verification::ModuleEnv,
    binder: Option<&str>,
) -> Vec<String> {
    use std::collections::BTreeSet;
    let mut allowed: BTreeSet<String> = BTreeSet::new();
    for p in &atom.params {
        allowed.insert(p.name.clone());
    }
    allowed.extend(atom.consumed_names());
    allowed.extend(atom.type_params.iter().cloned());
    allowed.insert("true".to_string());
    allowed.insert("false".to_string());
    if let Some(name) = binder {
        allowed.insert(name.to_string());
    }
    // Enum/struct/atom names appear as bare leaves in `Shape::Point`-style
    // field access and `atom_ref(name)` arguments.
    allowed.extend(module_env.enums.keys().cloned());
    allowed.extend(module_env.structs.keys().cloned());
    allowed.extend(module_env.atoms.keys().cloned());

    let mut out = BTreeSet::new();
    let bound = BTreeSet::new();
    collect_clause_free(expr, &bound, &allowed, &mut out);
    out.into_iter().collect()
}

/// Call names whose first argument is a quantifier-style binder variable
/// scoped over the remaining body argument: `forall(i, lo, hi, body)`.
fn is_binder_call(name: &str) -> bool {
    matches!(
        name,
        "forall" | "exists" | "sum" | "all" | "any" | "prod" | "count"
    )
}

fn collect_clause_free(
    expr: &crate::parser::Expr,
    bound: &std::collections::BTreeSet<String>,
    allowed: &std::collections::BTreeSet<String>,
    out: &mut std::collections::BTreeSet<String>,
) {
    use crate::parser::Expr;
    match expr {
        Expr::Variable(name) => {
            if !bound.contains(name) && !allowed.contains(name) {
                out.insert(name.clone());
            }
        }
        Expr::ArrayAccess(name, index) => {
            if !bound.contains(name) && !allowed.contains(name) {
                out.insert(name.clone());
            }
            collect_clause_free(index, bound, allowed, out);
        }
        Expr::BinaryOp(l, _, r) => {
            collect_clause_free(l, bound, allowed, out);
            collect_clause_free(r, bound, allowed, out);
        }
        Expr::Call(name, args)
            if is_binder_call(name) && args.len() >= 3 && matches!(args[0], Expr::Variable(_)) =>
        {
            // forall(i, lo, hi, body): lo/hi see the outer scope, body sees `i`.
            for a in &args[1..args.len() - 1] {
                collect_clause_free(a, bound, allowed, out);
            }
            let mut inner = bound.clone();
            if let Expr::Variable(binder) = &args[0] {
                inner.insert(binder.clone());
            }
            if let Some(body) = args.last() {
                collect_clause_free(body, &inner, allowed, out);
            }
        }
        Expr::Call(_, args) => {
            for a in args {
                collect_clause_free(a, bound, allowed, out);
            }
        }
        Expr::IfThenElse {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_clause_free(cond, bound, allowed, out);
            collect_clause_free_stmt(then_branch, &bound.clone(), allowed, out);
            collect_clause_free_stmt(else_branch, &bound.clone(), allowed, out);
        }
        Expr::Block(stmt) => collect_clause_free_stmt(stmt, bound, allowed, out),
        Expr::StructInit { fields, .. } => {
            for (_, v) in fields {
                collect_clause_free(v, bound, allowed, out);
            }
        }
        Expr::FieldAccess(e, _) => collect_clause_free(e, bound, allowed, out),
        Expr::Match { target, arms } => {
            collect_clause_free(target, bound, allowed, out);
            for arm in arms {
                let mut inner = bound.clone();
                collect_pattern_bindings(&arm.pattern, &mut inner);
                if let Some(g) = &arm.guard {
                    collect_clause_free(g, &inner, allowed, out);
                }
                collect_clause_free_stmt(&arm.body, &inner, allowed, out);
            }
        }
        Expr::Async { body } => collect_clause_free_stmt(body, bound, allowed, out),
        Expr::Await { expr } => collect_clause_free(expr, bound, allowed, out),
        Expr::AtomRef { .. } => {}
        Expr::CallRef { callee, args } => {
            collect_clause_free(callee, bound, allowed, out);
            for a in args {
                collect_clause_free(a, bound, allowed, out);
            }
        }
        Expr::Perform { args, .. } => {
            for a in args {
                collect_clause_free(a, bound, allowed, out);
            }
        }
        Expr::Lambda { params, body, .. } => {
            let mut inner = bound.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            collect_clause_free_stmt(body, &inner, allowed, out);
        }
        Expr::ChanSend { channel, value } => {
            collect_clause_free(channel, bound, allowed, out);
            collect_clause_free(value, bound, allowed, out);
        }
        Expr::ChanRecv { channel } => collect_clause_free(channel, bound, allowed, out),
        _ => {}
    }
}

fn collect_clause_free_stmt(
    stmt: &crate::parser::Stmt,
    bound: &std::collections::BTreeSet<String>,
    allowed: &std::collections::BTreeSet<String>,
    out: &mut std::collections::BTreeSet<String>,
) {
    use crate::parser::Stmt;
    match stmt {
        Stmt::Expr(e, _) => collect_clause_free(e, bound, allowed, out),
        Stmt::Let { value, .. } | Stmt::Assign { value, .. } => {
            collect_clause_free(value, bound, allowed, out)
        }
        Stmt::ArrayStore { index, value, .. } => {
            collect_clause_free(index, bound, allowed, out);
            collect_clause_free(value, bound, allowed, out);
        }
        Stmt::Block(stmts, _) => {
            let mut scope = bound.clone();
            for s in stmts {
                collect_clause_free_stmt(s, &scope, allowed, out);
                if let Stmt::Let { var, .. } = s {
                    scope.insert(var.clone());
                }
            }
        }
        Stmt::While {
            cond,
            invariant,
            decreases,
            body,
            ..
        } => {
            collect_clause_free(cond, bound, allowed, out);
            collect_clause_free(invariant, bound, allowed, out);
            if let Some(d) = decreases {
                collect_clause_free(d, bound, allowed, out);
            }
            collect_clause_free_stmt(body, bound, allowed, out);
        }
        Stmt::Acquire { body, .. } => collect_clause_free_stmt(body, bound, allowed, out),
        Stmt::Task { body, .. } => collect_clause_free_stmt(body, bound, allowed, out),
        Stmt::TaskGroup { children, .. } => {
            for c in children {
                collect_clause_free_stmt(c, bound, allowed, out);
            }
        }
        _ => {}
    }
}

fn collect_pattern_bindings(
    pattern: &crate::parser::Pattern,
    bound: &mut std::collections::BTreeSet<String>,
) {
    use crate::parser::Pattern;
    match pattern {
        Pattern::Variable(name) => {
            bound.insert(name.clone());
        }
        Pattern::Variant { fields, .. } => {
            for f in fields {
                collect_pattern_bindings(f, bound);
            }
        }
        _ => {}
    }
}

fn z3_dynamic_to_i64(value: &Dynamic) -> Option<i64> {
    value
        .as_int()
        .and_then(|int_value| int_value.as_i64())
        .or_else(|| format!("{}", value).parse::<i64>().ok())
}

/// Extract a concrete counterexample value from a Z3 model term, including
/// native `Str` values so replay can validate string builtin bodies.
/// `f64` encodings used by verification: `Int`, `Bool`, exact-rational `Real`
/// (default `f64`), and IEEE 754 `Float` (under `--ieee754-f64`).
/// `unsigned` is the leaf's declared `u64` type — the only `BV(64)` sort
/// that must decode without a sign.
fn z3_dynamic_to_cex_value(value: &Dynamic, unsigned: bool) -> Option<CexValue> {
    if let Some(string_value) = value.as_string().and_then(|s| s.as_string()) {
        return Some(CexValue::Str(string_value));
    }
    if let Some(int_value) = value.as_int().and_then(|v| v.as_i64()) {
        return Some(CexValue::Int(int_value));
    }
    // A machine-word leaf encodes as `BV(64)`. Which reading the numeral
    // takes comes from the declared type, not the sort: a `u64` leaf
    // decodes unsigned so replay keeps leaves >= 2^63, while an `i64`
    // under `--bitvec-i64` shares the same `BV(64)` sort but must keep
    // its negative values or the replay cannot reproduce the violation.
    if let Some(bv) = value.as_bv() {
        if bv.get_size() == 64 {
            if let Some(bits) = bv.as_u64() {
                return Some(if unsigned {
                    CexValue::UInt(bits)
                } else {
                    CexValue::Int(bits as i64)
                });
            }
        }
    }
    if let Some(bool_value) = value.as_bool().and_then(|v| v.as_bool()) {
        return Some(CexValue::Bool(bool_value));
    }
    if value.as_real().is_some() || value.as_float().is_some() {
        if let Some(float_value) = parse_z3_numeric_to_f64(&format!("{}", value)) {
            return Some(CexValue::Float(float_value));
        }
    }
    // Fall back to parsing the printed form (e.g. plain integers).
    let text = format!("{}", value);
    if let Ok(int_value) = text.parse::<i64>() {
        return Some(CexValue::Int(int_value));
    }
    parse_z3_numeric_to_f64(&text).map(CexValue::Float)
}

fn ensures_outcome_summary(
    context_reachability: ContextReachability,
    outcomes: &[(String, ClauseOutcome, Option<String>)],
) -> serde_json::Value {
    json!({
        "context_reachability": context_reachability,
        "ensures_outcomes": outcomes.iter().map(|(clause, outcome, label)| {
            let mut entry = json!({
                "clause": clause,
                "outcome": outcome,
            });
            if let Some(label) = label {
                entry["label"] = json!(label);
            }
            entry
        }).collect::<Vec<_>>(),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_visualizer_report(
    output_dir: &Path,
    status: &str,
    name: &str,
    a: &str,
    b: &str,
    reason: &str,
    counterexample: Option<&serde_json::Value>,
    failure_type: &str,
    semantic_feedback: Option<&serde_json::Value>,
    span: Option<&Span>,
    constraint_mappings: Option<&[ConstraintMapping]>,
    data_flow_trace: Option<&DataFlowTrace>,
    loss_vector: Option<&serde_json::Value>,
    diagnostics: Option<&[String]>,
    extra_fields: Option<&serde_json::Value>,
) {
    let mut report = json!({
        "status": status,
        "atom": name,
        "input_a": a,
        "input_b": b,
        "reason": reason,
        "z3_version": crate::verification::linked_z3_version_string()
    });
    if !failure_type.is_empty() {
        report["failure_type"] = json!(failure_type);
    }
    if let Some(ce) = counterexample {
        report["counterexample"] = ce.clone();
    }
    if let Some(sf) = semantic_feedback {
        report["semantic_feedback"] = sf.clone();
    }
    if let Some(trace) = data_flow_trace {
        report["data_flow_trace"] = json!(trace);
    }
    if reconstruction_loss_output_enabled() {
        if let Some(loss_vector) = loss_vector {
            report["loss_vector"] = loss_vector.clone();
        }
    }
    if let Some(diagnostics) = diagnostics {
        report["diagnostics"] = json!(diagnostics);
    }
    if let Some(serde_json::Value::Object(fields)) = extra_fields {
        for (key, value) in fields {
            report[key.as_str()] = value.clone();
        }
    }
    let skipped_clauses: Vec<_> = diagnostics
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.starts_with(SKIPPED_CLAUSE_PREFIX))
        .collect();
    report["skipped_clauses"] = json!(skipped_clauses.len());
    if !skipped_clauses.is_empty() {
        report["partial"] = json!(true);
        report["skipped_clause_details"] = json!(skipped_clauses
            .iter()
            .map(|message| json!({ "atom": name, "message": message }))
            .collect::<Vec<_>>());
    }
    if let Some(task_id) = orchestration_task_id_from_env() {
        report["task_id"] = json!(task_id);
    }
    if let Ok(fingerprint) = std::env::var("MUMEI_SOLVER_CONFIG_FINGERPRINT") {
        if !fingerprint.is_empty() {
            report["solver_config_fingerprint"] = json!(fingerprint);
        }
    }
    if let Ok(timeout_ms) = std::env::var("MUMEI_VERIFICATION_TIMEOUT_MS") {
        if let Ok(parsed_timeout_ms) = timeout_ms.parse::<u64>() {
            report["timeout_ms"] = json!(parsed_timeout_ms);
        }
    }
    if let Some(cancel_reason) = orchestration_cancel_reason_from_env() {
        report["cancel_reason"] = json!(cancel_reason);
    }
    if let Some(resource) = super::resource_limit::report() {
        report["verifier_resource"] = json!(resource);
    }
    // Use contextual suggestion when counterexample/unsat_core available, fallback to static
    let structured_unsat_core = semantic_feedback.and_then(|sf| sf.get("structured_unsat_core"));
    report["suggestion"] = if status == "inconclusive" && failure_type.is_empty() {
        json!("Inspect solver diagnostics before changing the contract.")
    } else {
        json!(build_contextual_suggestion(
            failure_type,
            counterexample,
            structured_unsat_core,
        ))
    };
    if let Some(s) = span {
        report["span"] = json!({
            "file": s.file,
            "line": s.line,
            "col": s.col,
            "len": s.len
        });
    }
    // Include constraint source locations from constraint mappings (Feature 2f)
    if let Some(mappings) = constraint_mappings {
        let type_locations: Vec<serde_json::Value> = mappings
            .iter()
            .filter(|m| m.span.line > 0)
            .map(|m| {
                json!({
                    "param": m.param_name,
                    "type": m.type_name.as_deref().unwrap_or(&m.base_type),
                    "file": m.span.file,
                    "line": m.span.line,
                    "col": m.span.col
                })
            })
            .collect();
        if !type_locations.is_empty() {
            report["type_definition_locations"] = json!(type_locations);
        }
    }
    StructuredFeedback::attach_to_report(&mut report);
    write_visualizer_report(output_dir, &report, false);
}

pub(crate) fn write_visualizer_report(output_dir: &Path, report: &serde_json::Value, pretty: bool) {
    let content = if pretty {
        serde_json::to_string_pretty(report).unwrap_or_else(|_| report.to_string())
    } else {
        report.to_string()
    };
    let _ = fs::create_dir_all(output_dir);
    let _ = fs::write(output_dir.join("report.json"), content);
    VISUALIZER_REPORT_CAPTURE.with_borrow_mut(|capture| {
        if let Some(slot) = capture {
            *slot = Some(report.clone());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::HashMap;

    #[test]
    fn resource_exhaustion_does_not_override_a_confirmed_rejection() {
        let limit = std::num::NonZeroU32::new(1);
        super::super::with_verifier_resource_limit(limit, || {
            let span = Span::default();
            let rejected = MumeiError::verification_at("confirmed violation", span.clone())
                .with_verdict(VerdictKind::Rejected)
                .with_counterexample(Some(json!({"x": 1})));

            let ctx = Context::new(&super::super::resource_limit::config());
            let solver = Solver::new(&ctx);
            let x = Int::new_const(&ctx, "auxiliary_witness");
            solver.assert(&x.gt(&Int::from_i64(&ctx, 0)));
            assert_eq!(
                super::super::resource_limit::check(&solver),
                SatResult::Unknown
            );

            assert_eq!(
                resource_exhaustion_without_rejection(None, &span).and_then(|err| err.verdict()),
                Some(VerdictKind::Inconclusive)
            );
            assert!(resource_exhaustion_without_rejection(Some(&rejected), &span).is_none());
        });
    }

    #[test]
    fn check_convergence_requires_three_zero_loss_successes() {
        let history = vec![
            ConvergenceIteration {
                verification_result: "sat".to_string(),
                reconstruction_loss: Some(ReconstructionLoss::from_counter_example(
                    "result > 0",
                    HashMap::from([("x".to_string(), Value::from(1))]),
                )),
            },
            ConvergenceIteration {
                verification_result: "unsat".to_string(),
                reconstruction_loss: None,
            },
            ConvergenceIteration {
                verification_result: "lean_verified".to_string(),
                reconstruction_loss: Some(ReconstructionLoss::from_counter_example(
                    "result > 0",
                    HashMap::new(),
                )),
            },
            ConvergenceIteration {
                verification_result: "unsat".to_string(),
                reconstruction_loss: None,
            },
        ];

        let decision = check_convergence(
            &history,
            DEFAULT_SELF_CORRECTION_REQUIRED_SUCCESSES,
            DEFAULT_SELF_CORRECTION_MAX_REPAIRS,
            100,
            Some(1000),
        );

        assert!(decision.converged);
        assert!(decision.should_stop);
        assert_eq!(decision.consecutive_successes, 3);
        assert_eq!(decision.repair_attempts, 1);
        assert_eq!(decision.stop_reason.as_deref(), Some("converged"));
    }

    #[test]
    fn check_convergence_stops_on_max_repairs_or_token_cost() {
        let failures = vec![
            ConvergenceIteration {
                verification_result: "sat".to_string(),
                reconstruction_loss: None,
            },
            ConvergenceIteration {
                verification_result: "unknown".to_string(),
                reconstruction_loss: None,
            },
        ];

        let repair_decision = check_convergence(&failures, 3, 2, 10, Some(100));
        assert!(!repair_decision.converged);
        assert!(repair_decision.should_stop);
        assert_eq!(
            repair_decision.stop_reason.as_deref(),
            Some("max_repairs_exhausted")
        );

        let token_decision = check_convergence(&failures[..1], 3, 10, 101, Some(100));
        assert!(!token_decision.converged);
        assert!(token_decision.should_stop);
        assert_eq!(
            token_decision.stop_reason.as_deref(),
            Some("token_cost_exceeded")
        );
    }
}
