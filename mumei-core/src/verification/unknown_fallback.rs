use super::{Bool, Context, SatResult, Solver};
use std::time::Duration;

pub(crate) const UNKNOWN_FALLBACK_MAX_TIMEOUT_MS: u64 =
    super::spec_validation::DEFAULT_SPEC_VALIDATION_TIMEOUT_MS;
pub(crate) const UNKNOWN_FALLBACK_RESOURCE_LIMIT: u32 = 1_000_000;

pub(crate) fn unknown_fallback_budget_ms(timeout_ms: u64) -> u64 {
    timeout_ms.clamp(1, UNKNOWN_FALLBACK_MAX_TIMEOUT_MS)
}

pub(crate) fn recheck_unknown_with_smt_tactic<'ctx>(
    ctx: &'ctx Context,
    assertions: &[Bool<'ctx>],
    tracked: &[Bool<'ctx>],
    timeout_ms: u64,
) -> SatResult {
    let retry_solver = smt_tactic_solver(ctx, assertions, tracked, timeout_ms);
    super::phase_artifacts::check(&retry_solver)
}

/// The assertions must be snapshotted before the first check because Z3 may
/// replace the solver's assertions with preprocessed forms during `check`.
pub(crate) fn smt_tactic_solver<'ctx>(
    ctx: &'ctx Context,
    assertions: &[Bool<'ctx>],
    tracked: &[Bool<'ctx>],
    timeout_ms: u64,
) -> Solver<'ctx> {
    let budget_ms = unknown_fallback_budget_ms(timeout_ms);
    let tactic = z3::Tactic::new(ctx, "smt").try_for(Duration::from_millis(budget_ms));
    let retry_solver = tactic.solver();
    let mut params = z3::Params::new(ctx);
    params.set_u32("timeout", u32::try_from(budget_ms).unwrap_or(u32::MAX));
    params.set_u32(
        "rlimit",
        super::resource_limit::retry_limit(UNKNOWN_FALLBACK_RESOURCE_LIMIT),
    );
    retry_solver.set_params(&params);

    for assertion in assertions {
        retry_solver.assert(assertion);
    }
    for literal in tracked {
        retry_solver.assert(literal);
    }

    retry_solver
}

#[cfg(test)]
mod tests {
    use super::*;
    use z3::ast::{Ast, Int};
    use z3::{Config, Context};

    #[test]
    fn unknown_fallback_rechecks_bounded_product_as_unsat() {
        let ctx = Context::new(&Config::new());
        let solver = Solver::new(&ctx);
        let a = Int::new_const(&ctx, "unknown_fallback_a");
        let b = Int::new_const(&ctx, "unknown_fallback_b");
        let result = Int::new_const(&ctx, "unknown_fallback_result");
        let zero = Int::from_i64(&ctx, 0);
        let hundred = Int::from_i64(&ctx, 100);

        solver.assert(&a.ge(&zero));
        solver.assert(&a.le(&hundred));
        solver.assert(&b.ge(&zero));
        solver.assert(&b.le(&hundred));
        solver.assert(&result._eq(&(&a * &b)));
        solver.assert(&result.ge(&zero).not());

        let assertions = solver.get_assertions();
        assert_eq!(
            recheck_unknown_with_smt_tactic(&ctx, &assertions, &[], 5_000),
            SatResult::Unsat
        );
    }

    #[test]
    fn unknown_fallback_asserts_tracked_literals() {
        let ctx = Context::new(&Config::new());
        let solver = Solver::new(&ctx);
        let x = Int::new_const(&ctx, "unknown_fallback_tracked_x");
        let p = Bool::new_const(&ctx, "unknown_fallback_tracked_p");

        solver.assert_and_track(&x.gt(&Int::from_i64(&ctx, 5)), &p);
        solver.assert(&x.lt(&Int::from_i64(&ctx, 3)));
        let assertions = solver.get_assertions();

        assert_eq!(
            recheck_unknown_with_smt_tactic(&ctx, &assertions, &[p], 5_000),
            SatResult::Unsat
        );
        assert_eq!(
            recheck_unknown_with_smt_tactic(&ctx, &assertions, &[], 5_000),
            SatResult::Sat
        );
    }

    #[test]
    fn unknown_fallback_budget_is_clamped() {
        assert_eq!(unknown_fallback_budget_ms(10_000), 5_000);
        assert_eq!(unknown_fallback_budget_ms(1), 1);
        assert_eq!(unknown_fallback_budget_ms(0), 1);
    }

    #[test]
    fn unknown_fallback_honors_the_verifier_resource_limit() {
        let check = || {
            let ctx = Context::new(&Config::new());
            let x = Int::new_const(&ctx, "retry_resource_x");
            let zero = Int::from_i64(&ctx, 0);
            let assertions = [x.lt(&zero), x.ge(&zero)];
            recheck_unknown_with_smt_tactic(&ctx, &assertions, &[], 1000)
        };
        let (bounded, resource) =
            super::super::with_verifier_resource_limit(std::num::NonZeroU32::new(1), check);
        assert_eq!(bounded, SatResult::Unknown);
        let resource = resource.unwrap();
        assert!(resource.unknown_retry_fired);
        assert!(resource.exhausted);
        assert_eq!(check(), SatResult::Unsat);
    }
}
