use super::{Config, MumeiError, SatResult, Solver, Span, VerdictKind};
use std::cell::Cell;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct VerifierResourceReport {
    pub limit: NonZeroU32,
    pub unknown_retry_fired: bool,
    pub exhausted: bool,
}

thread_local! {
    static ACTIVE: Cell<Option<VerifierResourceReport>> = const { Cell::new(None) };
}

/// Runs a normal verifier operation with a per-query Z3 resource limit, without
/// changing Z3's process-global settings. The verifier runs on this thread.
pub fn with_verifier_resource_limit<T>(
    limit: Option<NonZeroU32>,
    run: impl FnOnce() -> T,
) -> (T, Option<VerifierResourceReport>) {
    let Some(limit) = limit else {
        return (run(), None);
    };
    struct Restore(Option<VerifierResourceReport>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ACTIVE.set(self.0);
        }
    }
    let _restore = Restore(ACTIVE.replace(Some(VerifierResourceReport {
        limit,
        unknown_retry_fired: false,
        exhausted: false,
    })));
    let result = run();
    (result, report())
}

pub(crate) fn report() -> Option<VerifierResourceReport> {
    ACTIVE.get()
}

pub(crate) fn merge_observations(other: VerifierResourceReport) {
    if let Some(mut report) = report() {
        report.unknown_retry_fired |= other.unknown_retry_fired;
        report.exhausted |= other.exhausted;
        ACTIVE.set(Some(report));
    }
}

pub(crate) fn config() -> Config {
    let mut cfg = Config::new();
    if let Some(report) = report() {
        cfg.set_param_value("rlimit", &report.limit.to_string());
    }
    cfg
}

pub(crate) fn retry_limit(default: u32) -> u32 {
    report().map_or(default, |report| default.min(report.limit.get()))
}

pub(crate) fn check(solver: &Solver<'_>) -> SatResult {
    check_with_stats(solver, || solver.check())
}

pub(crate) fn check_with_stats(solver: &Solver<'_>, run: impl FnOnce() -> SatResult) -> SatResult {
    observe_check(solver, None, run)
}

pub(crate) fn check_retry(solver: &Solver<'_>, limit: u32) -> SatResult {
    observe_check(solver, Some(limit), || solver.check())
}

fn observe_check(
    solver: &Solver<'_>,
    retry_limit: Option<u32>,
    run: impl FnOnce() -> SatResult,
) -> SatResult {
    let Some(mut report) = report() else {
        return run();
    };
    if retry_limit.is_some() {
        report.unknown_retry_fired = true;
    }
    let limit = retry_limit.unwrap_or(report.limit.get());
    let rlimit = || super::profiler::extract_rlimit_from_stats(&solver.get_statistics());
    let before = rlimit();
    let result = run();
    if result == SatResult::Unknown
        && solver.get_reason_unknown().is_some_and(|reason| {
            crate::structured_feedback::classify_outcome(
                crate::structured_feedback::OutcomeEvidence::SolverUnknown {
                    reason: &reason,
                    timeout_configured: false,
                },
            ) == crate::structured_feedback::OutcomeClass::ResourceLimit
                // Tactic solvers can report cancellation for either timeout
                // or resource exhaustion. Their counter disambiguates it.
                || (matches!(reason.as_str(), "canceled" | "cancelled")
                    && rlimit().saturating_sub(before) >= u64::from(limit))
        })
    {
        report.exhausted = true;
    }
    ACTIVE.set(Some(report));
    result
}

pub(crate) fn exhaustion_error(span: &Span) -> Option<MumeiError> {
    let report = report().filter(|report| report.exhausted)?;
    let reason = format!("Z3 resource limit exceeded (rlimit {})", report.limit);
    Some(
        MumeiError::verification_at(&reason, span.clone())
            .with_verdict(VerdictKind::Inconclusive)
            .with_solver_unknown_reason(reason, false),
    )
}
