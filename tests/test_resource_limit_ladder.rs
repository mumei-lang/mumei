use mumei_core::hir::{lower_atom_to_hir_with_env, HirAtom};
use mumei_core::parser::{parse_module_checked, Item, TrustLevel};
use mumei_core::structured_feedback::{classify_outcome, OutcomeClass, OutcomeEvidence};
use mumei_core::verification::{
    linked_z3_version_string, query_cache, verify_with_verification_config,
    z3_result_from_error_message, ModuleEnv, MumeiError, VerdictKind, VerificationConfig,
    COVER_SOLVER_UNKNOWN, TEMPORAL_MERGE_BUDGET_EXCEEDED,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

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
    fn parse(name: &'static str, source: &str) -> Result<Self, String> {
        let items = parse_module_checked(source).map_err(|errors| errors.join("; "))?;
        let [Item::Atom(atom)] = items.as_slice() else {
            return Err("expected one standalone atom".into());
        };
        if atom.trust_level != TrustLevel::Verified {
            return Err("expected a checked, non-trusted atom".into());
        }
        let mut env = ModuleEnv::new();
        env.register_atom(atom);
        let atom = lower_atom_to_hir_with_env(atom, Some(&env));
        Ok(Self { name, atom, env })
    }

    fn run(&self, config: &VerificationConfig, z3_version: &str) -> (Outcome, Option<String>) {
        let output = match tempfile::tempdir() {
            Ok(output) => output,
            Err(error) => return (Outcome::NotRun, Some(error.to_string())),
        };
        match verify_with_verification_config(&self.atom, output.path(), &self.env, config) {
            Ok(_) => match check_verified_report(output.path(), &self.atom.atom.name, z3_version) {
                Ok(()) => (Outcome::Verified, None),
                Err(error) => (Outcome::NotRun, Some(error)),
            },
            Err(error) => (classify_error(&error), Some(error.to_string())),
        }
    }
}

fn check_verified_report(output: &Path, atom: &str, z3_version: &str) -> Result<(), String> {
    let bytes = std::fs::read(output.join("report.json"))
        .map_err(|error| format!("cannot read proof report: {}", error.kind()))?;
    let report: Value =
        serde_json::from_slice(&bytes).map_err(|error| format!("invalid proof JSON: {error}"))?;
    if report["atom"] != atom || report["z3_version"] != z3_version {
        return Err("proof report has the wrong atom or linked Z3 version".into());
    }
    if report["status"] != "success"
        || report["context_reachability"] != "reachable"
        || report["skipped_clauses"] != 0
        || report
            .get("partial")
            .is_some_and(|partial| partial != false)
        || report.get("counterexample").is_some()
    {
        return Err("proof report is not a complete, reachable success".into());
    }
    if !report["ensures_outcomes"]
        .as_array()
        .is_some_and(|clauses| {
            !clauses.is_empty()
                && clauses.iter().all(|clause| {
                    clause["outcome"] == "proved"
                        && clause["clause"]
                            .as_str()
                            .is_some_and(|text| !text.trim().is_empty())
                })
        })
    {
        return Err("proof report lacks proved postconditions".into());
    }
    Ok(())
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
        Some(
            "resource_limit" | "unknown" | COVER_SOLVER_UNKNOWN | TEMPORAL_MERGE_BUDGET_EXCEEDED,
        ) => Outcome::Inconclusive,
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

    let z3_version = linked_z3_version_string();
    println!("resource-limit ladder linked Z3: {z3_version}");
    let fixtures: Vec<_> = CORPUS
        .iter()
        .map(|&(name, source)| {
            Fixture::parse(name, source).unwrap_or_else(|error| panic!("{name}: {error}"))
        })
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
        let (outcome, detail) = fixture.run(&config, &z3_version);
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
            let (outcome, detail) = fixture.run(&config, &z3_version);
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
        "z3_version": z3_version,
        "fixtures_run": fixtures.len(),
        "baseline_verified": fixtures.len(),
        "ladder_steps_compared": steps_compared,
        "ladder_attempts": attempts,
        "ladder_comparisons": comparisons,
        "ladder_outcomes": totals,
        "steps": steps,
        "not_covered": {
            "bounded_unconfirmed": attempts,
            "verified_bounded_unconfirmed": totals[&Verified],
            "wall_time_timeout": wall_time_timeouts,
            "diagnostic_runs": "excluded",
            "dependency_and_cache_oracle": "#2056 not used",
            "per_obligation_deterministic_cost": "#2060 not used",
            "remaining_fixtures": "outside this pilot corpus",
        },
    });
    println!("resource-limit ladder: {summary}");
    assert_eq!(comparisons + totals[&NotRun] + wall_time_timeouts, attempts);
    assert!(failures.is_empty(), "invalid ladder results: {failures:#?}");
    assert_eq!(
        steps_compared,
        LIMITS.len(),
        "lower rung without a comparison"
    );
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
    let with_reason = |reason: &str, timeout_configured| {
        let mut error = inconclusive("Z3 returned unknown");
        if let MumeiError::VerificationError {
            solver_unknown_reason,
            ..
        } = &mut error
        {
            *solver_unknown_reason = Some(Box::new((reason.to_owned(), timeout_configured)));
        }
        error
    };
    let mut encoding_error = inconclusive("Z3 returned unknown");
    if let MumeiError::VerificationError { encoding_error, .. } = &mut encoding_error {
        *encoding_error = true;
    }

    for (error, expected) in [
        (with_reason("timeout", false), WallTimeTimeout),
        (with_reason("canceled", true), WallTimeTimeout),
        (with_reason("  CANCELLED  ", true), WallTimeTimeout),
        (with_reason("canceled", false), Inconclusive),
        (
            with_reason("max. resource limit exceeded", true),
            Inconclusive,
        ),
        (with_reason("RLIMIT", true), Inconclusive),
        (with_reason("unknown", true), Inconclusive),
        (with_reason("unsupported", true), NotRun),
        (with_reason("incomplete (theory quantifiers)", true), NotRun),
        (inconclusive("Z3 returned unknown"), Inconclusive),
        (
            inconclusive("Z3 returned unknown while checking cover clause"),
            Inconclusive,
        ),
        (inconclusive("Constraint budget exceeded"), Inconclusive),
        (
            inconclusive("Constraint budget exceeded for temporal effect merge"),
            Inconclusive,
        ),
        (inconclusive("Z3 NLSat timeout"), WallTimeTimeout),
        (inconclusive("atom timeout"), NotRun),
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

#[test]
fn ladder_requires_a_complete_report_from_the_requested_atom_and_library() {
    let output = tempfile::tempdir().unwrap();
    let dir = output.path();
    let report_path = dir.join("report.json");
    let valid = json!({
        "atom": "fixture",
        "z3_version": "4.14.1.0",
        "status": "success",
        "context_reachability": "reachable",
        "skipped_clauses": 0,
        "ensures_outcomes": [{"clause": "result == x", "outcome": "proved"}],
    });
    assert!(check_verified_report(dir, "fixture", "4.14.1.0").is_err());
    for invalid in ["", "{", "{} {}"] {
        std::fs::write(&report_path, invalid).unwrap();
        assert!(check_verified_report(dir, "fixture", "4.14.1.0").is_err());
    }
    for (field, invalid) in [
        ("atom", json!("other")),
        ("z3_version", json!("4.8.12.0")),
        ("status", json!("failed")),
        ("context_reachability", json!("unknown")),
        ("skipped_clauses", json!(1)),
        ("partial", json!(true)),
        ("counterexample", json!({"x": 0})),
        ("ensures_outcomes", json!([])),
        ("ensures_outcomes", json!([{"outcome": "proved"}])),
        (
            "ensures_outcomes",
            json!([{"clause": "result == x", "outcome": "unproved"}]),
        ),
    ] {
        let mut report = valid.clone();
        report[field] = invalid;
        std::fs::write(&report_path, report.to_string()).unwrap();
        assert!(
            check_verified_report(dir, "fixture", "4.14.1.0").is_err(),
            "{field}"
        );
    }
    std::fs::write(&report_path, valid.to_string()).unwrap();
    assert!(check_verified_report(dir, "fixture", "4.14.1.0").is_ok());
}

#[test]
fn ladder_requires_a_parseable_standalone_verified_fixture() {
    let valid = CORPUS[0].1;
    for (case, source) in [
        ("empty", String::new()),
        (
            "parse error",
            format!("{valid}\nunexpected_top_level_token"),
        ),
        ("trusted", format!("trusted {valid}")),
        ("multiple atoms", format!("{valid}\n{valid}")),
    ] {
        assert!(Fixture::parse("invalid", &source).is_err(), "{case}");
    }
    assert!(Fixture::parse("valid", valid).is_ok());
}
