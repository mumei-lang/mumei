use mumei_core::hir::{lower_atom_to_hir_with_env, HirAtom};
use mumei_core::parser::{parse_module_checked, Item, TrustLevel};
use mumei_core::structured_feedback::{classify_outcome, OutcomeClass, OutcomeEvidence};
use mumei_core::verification::{
    query_cache, verify_with_verification_config, z3_result_from_error_message, ModuleEnv,
    MumeiError, VerdictKind, VerificationConfig,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const CORPUS: &[(&str, &str)] = &[
    (
        "bounds",
        include_str!("../examples/contract_patterns/bounds.mm"),
    ),
    (
        "array",
        include_str!("../examples/contract_patterns/array.mm"),
    ),
    (
        "aggregation",
        include_str!("../examples/contract_patterns/aggregation.mm"),
    ),
];
const LIMITS: [u32; 3] = [100_000, 1_000, 1];

struct Fixture {
    name: &'static str,
    atom: HirAtom,
    env: ModuleEnv,
}

impl Fixture {
    fn parse(name: &'static str, source: &str) -> Self {
        let items = parse_module_checked(source).expect("corpus fixture parses");
        let [Item::Atom(atom)] = items.as_slice() else {
            panic!("{name}: expected one standalone atom");
        };
        assert_eq!(atom.trust_level, TrustLevel::Verified, "{name}");
        let mut env = ModuleEnv::new();
        env.register_atom(atom);
        let atom = lower_atom_to_hir_with_env(atom, Some(&env));
        Self { name, atom, env }
    }

    fn run(&self, config: &VerificationConfig) -> (Outcome, Option<String>) {
        let output = tempfile::tempdir().expect("isolated verification output");
        match verify_with_verification_config(&self.atom, output.path(), &self.env, config) {
            Ok(_) => {
                let report: Value = serde_json::from_slice(
                    &std::fs::read(output.path().join("report.json")).expect("fresh proof report"),
                )
                .expect("valid proof report");
                assert_eq!(report["status"], "success", "{report}");
                assert_eq!(report["context_reachability"], "reachable", "{report}");
                let clauses = report["ensures_outcomes"]
                    .as_array()
                    .expect("ensures outcomes");
                assert!(!clauses.is_empty(), "{report}");
                assert!(
                    clauses.iter().all(|clause| clause["outcome"] == "proved"),
                    "{report}"
                );
                (Outcome::Verified, None)
            }
            Err(error) => (classify_error(&error), Some(error.to_string())),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Verified,
    Inconclusive,
    Failed,
    NotRun,
    WallTimeTimeout,
}

fn classify_error(error: &MumeiError) -> Outcome {
    if error.verdict() == Some(VerdictKind::Rejected)
        || matches!(
            error,
            MumeiError::VerificationError {
                counterexample: Some(_),
                ..
            }
        )
    {
        return Outcome::Failed;
    }
    if error.is_encoding_error() || error.verdict() != Some(VerdictKind::Inconclusive) {
        return Outcome::NotRun;
    }
    if let Some((reason, timeout_configured)) = error.solver_unknown_reason() {
        return match classify_outcome(OutcomeEvidence::SolverUnknown {
            reason,
            timeout_configured,
        }) {
            OutcomeClass::Timeout => Outcome::WallTimeTimeout,
            OutcomeClass::ResourceLimit | OutcomeClass::Unknown => Outcome::Inconclusive,
            _ => Outcome::NotRun,
        };
    }
    match z3_result_from_error_message(&error.to_string()) {
        Some("resource_limit" | "unknown") => Outcome::Inconclusive,
        Some("timeout") => Outcome::WallTimeTimeout,
        _ => Outcome::NotRun,
    }
}

struct RestoreRlimit(String);

impl Drop for RestoreRlimit {
    fn drop(&mut self) {
        z3::set_global_param("rlimit", &self.0);
    }
}

#[test]
fn resource_limit_ladder_preserves_verified_or_inconclusive_outcomes() {
    use Outcome::*;

    let fixtures: Vec<_> = CORPUS
        .iter()
        .map(|&(name, source)| Fixture::parse(name, source))
        .collect();
    assert!(!fixtures.is_empty(), "missing baseline fixtures");
    assert!(LIMITS.windows(2).all(|pair| pair[0] > pair[1]) && LIMITS.last() > Some(&0));
    assert!(
        !query_cache::enabled(),
        "run the ladder with the query cache disabled"
    );
    assert!(
        std::env::var_os("MUMEI_VERIFICATION_TIMEOUT_MS").is_none(),
        "run the ladder without an ambient timeout override"
    );

    let default_rlimit = z3::get_global_param("rlimit").expect("Z3 exposes its resource limit");
    assert_eq!(default_rlimit, "0", "baseline must use the default rlimit");
    let _restore = RestoreRlimit(default_rlimit);
    let config = VerificationConfig::default();
    for fixture in &fixtures {
        let (outcome, detail) = fixture.run(&config);
        assert_eq!(outcome, Verified, "{} baseline: {detail:?}", fixture.name);
    }

    let mut totals = BTreeMap::from([(Verified, 0), (Inconclusive, 0), (Failed, 0), (NotRun, 0)]);
    let mut wall_time_timeouts = 0;
    let mut failures = Vec::new();
    let mut compared_per_fixture = vec![0; fixtures.len()];
    let mut steps = Vec::new();
    let mut steps_compared = 0;
    for limit in LIMITS {
        // Only this test in the integration binary uses Z3; its fresh contexts inherit this default.
        z3::set_global_param("rlimit", &limit.to_string());
        let mut comparisons = 0;
        let mut runs = Vec::new();
        for (index, fixture) in fixtures.iter().enumerate() {
            let (outcome, detail) = fixture.run(&config);
            match outcome {
                WallTimeTimeout => wall_time_timeouts += 1,
                _ => {
                    *totals.get_mut(&outcome).expect("ladder outcome") += 1;
                    if outcome != NotRun {
                        comparisons += 1;
                        compared_per_fixture[index] += 1;
                    }
                }
            }
            if matches!(outcome, Failed | NotRun) {
                failures.push(format!(
                    "{} at {limit}: {outcome:?}: {detail:?}",
                    fixture.name
                ));
            }
            runs.push(json!({"fixture": fixture.name, "outcome": outcome}));
        }
        // Normal reports do not reliably mark all retries, including successful ones.
        // The fallback can use rlimit 1,000,000, so no lower run certifies its requested bound.
        steps_compared += usize::from(comparisons > 0);
        steps.push(json!({
            "requested_rlimit": limit,
            "comparisons": comparisons,
            "bounded_unconfirmed": runs.len(),
            "runs": runs,
        }));
    }

    let attempts = LIMITS.len() * fixtures.len();
    let comparisons: usize = compared_per_fixture.iter().sum();
    let summary = json!({
        "fixtures_run": fixtures.len(),
        "baseline_verified": fixtures.len(),
        "ladder_steps_compared": steps_compared,
        "ladder_comparisons": comparisons,
        "ladder_outcomes": totals,
        "steps": steps,
        "not_covered": {
            "bounded_unconfirmed": attempts,
            "verified_bounded_unconfirmed": totals[&Verified],
            "wall_time_timeout": wall_time_timeouts,
            "diagnostic_runs": "excluded",
            "dependency_and_cache_oracle": "#2056 not merged; not used",
            "per_obligation_deterministic_cost": "#2060 not merged; not used",
            "remaining_fixtures": "outside this pilot corpus",
        },
    });
    println!("resource-limit ladder: {summary}");
    assert_eq!(comparisons + totals[&NotRun] + wall_time_timeouts, attempts);
    assert!(failures.is_empty(), "invalid ladder results: {failures:#?}");
    assert!(steps_compared > 0, "no lower step compared");
    assert!(
        compared_per_fixture.iter().all(|&count| count > 0),
        "fixture without a lower comparison"
    );
}

#[test]
fn resource_limit_ladder_outcome_classification() {
    use Outcome::*;

    let inconclusive = |message| {
        MumeiError::verification_at(message, Default::default())
            .with_verdict(VerdictKind::Inconclusive)
    };
    let with_reason = |reason: &str| {
        let mut error = inconclusive("Z3 returned unknown");
        if let MumeiError::VerificationError {
            solver_unknown_reason,
            ..
        } = &mut error
        {
            *solver_unknown_reason = Some(Box::new((reason.to_owned(), true)));
        }
        error
    };
    let mut encoding_error = inconclusive("Z3 returned unknown");
    if let MumeiError::VerificationError { encoding_error, .. } = &mut encoding_error {
        *encoding_error = true;
    }

    for (error, expected) in [
        (with_reason("timeout"), WallTimeTimeout),
        (with_reason("canceled"), WallTimeTimeout),
        (with_reason("max. resource limit exceeded"), Inconclusive),
        (with_reason("unknown"), Inconclusive),
        (with_reason("unsupported"), NotRun),
        (inconclusive("Z3 returned unknown"), Inconclusive),
        (inconclusive("Constraint budget exceeded"), Inconclusive),
        (inconclusive("Z3 NLSat timeout"), WallTimeTimeout),
        (inconclusive("spurious counterexample"), NotRun),
        (
            inconclusive("Z3 returned unknown").with_counterexample(Some(json!({"x": "1"}))),
            Failed,
        ),
        (
            inconclusive("resource limit").with_verdict(VerdictKind::Rejected),
            Failed,
        ),
        (
            MumeiError::verification_at("resource limit", Default::default()),
            NotRun,
        ),
        (encoding_error, NotRun),
        (MumeiError::codegen("tool did not execute"), NotRun),
    ] {
        assert_eq!(classify_error(&error), expected, "{error:?}");
    }
}
