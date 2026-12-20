mod common;

use common::{
    assert_validator_rejects_vacuous_reports, OracleNonVacuityReport, OracleRequirements,
};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const CACHE_EQUIVALENT_ATOMS: &str = r#"
atom first(x: i64) -> i64
requires: x >= 0;
ensures: result == 0;
body: 0;

atom second(y: i64) -> i64
requires: y >= 0;
ensures: result == 0;
body: 0;
"#;

const UNKNOWN_DIRECT_CALL: &str = r#"
atom fermat_req(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0 && x * x * x + y * y * y != z * z * z;
body: 0;

atom direct_caller(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
body: fermat_req(x, y, z);
"#;

struct Run {
    _dir: tempfile::TempDir,
    output: Output,
    report: Value,
    certificate: Value,
    text: String,
}

fn verify(source: &str, home: &Path, cache_mode: Option<&str>, timeout_ms: Option<&str>) -> Run {
    verify_with_artifacts(source, home, cache_mode, timeout_ms, false)
}

fn verify_with_artifacts(
    source: &str,
    home: &Path,
    cache_mode: Option<&str>,
    timeout_ms: Option<&str>,
    phase_artifacts: bool,
) -> Run {
    let dir = tempfile::Builder::new()
        .prefix("mumei_query_cache_")
        .tempdir()
        .expect("create fresh run directory");
    let home_cache = home.join(".cache");
    fs::create_dir_all(&home_cache).expect("create isolated HOME cache");
    let fixture = dir.path().join("main.mm");
    let certificate_path = dir.path().join("proof.json");
    let report_dir = dir.path().join("reports");
    fs::create_dir_all(&report_dir).expect("create report directory");
    fs::write(&fixture, source).expect("write fixture");

    let binary =
        std::env::var_os("MUMEI_TEST_BIN").unwrap_or_else(|| env!("CARGO_BIN_EXE_mumei").into());
    let mut command = Command::new(binary);
    command
        .arg("verify")
        .arg(&fixture)
        .arg("--json")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&certificate_path)
        .arg("--report-dir")
        .arg(&report_dir);
    if let Some(timeout_ms) = timeout_ms {
        command.arg("--solver-timeout").arg(timeout_ms);
    }
    if phase_artifacts {
        command
            .arg("--keep-phase-artifacts")
            .arg(dir.path().join("phases"));
    }
    let mut command = command
        .env("HOME", home)
        .env("XDG_CACHE_HOME", &home_cache)
        .env_remove("CARGO_MANIFEST_DIR")
        .env_remove("MUMEI_STD_PATH")
        .env_remove("MUMEI_PROOF_BUNDLE")
        .env_remove("MUMEI_PROOF_STORE")
        .env_remove("MUMEI_VERIFICATION_TIMEOUT_MS")
        .env_remove("MUMEI_QUERY_CACHE")
        .current_dir(dir.path());
    if let Some(cache_mode) = cache_mode {
        command = command.env("MUMEI_QUERY_CACHE", cache_mode);
    }
    let output = command.output().expect("run mumei verify");
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json_start = output
        .stdout
        .iter()
        .position(|byte| *byte == b'{')
        .unwrap_or_else(|| panic!("no JSON in verify output:\n{text}"));
    let report = serde_json::from_slice(&output.stdout[json_start..])
        .unwrap_or_else(|error| panic!("invalid verify JSON: {error}\n{text}"));
    let certificate: Value = serde_json::from_slice(
        &fs::read(&certificate_path)
            .unwrap_or_else(|_| panic!("missing proof certificate:\n{text}")),
    )
    .unwrap_or_else(|error| panic!("invalid proof certificate: {error}\n{text}"));

    Run {
        _dir: dir,
        output,
        report,
        certificate,
        text,
    }
}

fn atom_certificate<'a>(run: &'a Run, name: &str) -> &'a Value {
    run.certificate["atoms"]
        .as_array()
        .and_then(|atoms| atoms.iter().find(|atom| atom["name"] == name))
        .unwrap_or_else(|| panic!("missing certificate for {name}:\n{}", run.text))
}

fn assert_atom_verified(run: &Run, name: &str) {
    assert_eq!(
        atom_certificate(run, name)["status"],
        "verified",
        "{name} should verify:\n{}",
        run.text
    );
}

fn atom_statuses(run: &Run) -> Vec<String> {
    ["first", "second"]
        .into_iter()
        .map(|name| {
            atom_certificate(run, name)["status"]
                .as_str()
                .expect("atom status")
                .to_string()
        })
        .collect()
}

fn sum_atom(name: &str, body: &str) -> String {
    format!(
        r#"
atom {name}(arr: [i64], n: i64) -> i64
requires: n == 1 && len(arr) >= 1;
ensures: result == sum(k, 0, n, arr[k]);
body: sum(k, 0, n, {body});
"#
    )
}

fn fold_sum_source() -> String {
    let source = include_str!("../std/list.mm");
    let start = source.find("atom fold_sum(").expect("fold_sum declaration");
    let atom = &source[start..];
    let end = atom.find("\n};").expect("fold_sum body terminator");
    atom[..end + 3].to_string()
}

#[test]
fn cache_off_cold_and_warm_runs_have_equal_verdicts_and_warm_hits() {
    let off_home = tempfile::tempdir().expect("create cache-off HOME");
    let cache_home = tempfile::tempdir().expect("create cache-on HOME");
    let cache_root = cache_home.path().join(".mumei/query-cache");
    assert!(!cache_root.exists(), "cold cache HOME must start empty");

    let off = verify(CACHE_EQUIVALENT_ATOMS, off_home.path(), Some("0"), None);
    let cold = verify(CACHE_EQUIVALENT_ATOMS, cache_home.path(), Some("on"), None);
    let warm = verify(
        CACHE_EQUIVALENT_ATOMS,
        cache_home.path(),
        Some("true"),
        None,
    );

    for run in [&off, &cold, &warm] {
        assert_eq!(run.report["status"], "success", "{}", run.text);
        assert_eq!(run.output.status.code(), Some(0), "{}", run.text);
        assert_atom_verified(run, "first");
        assert_atom_verified(run, "second");
    }
    assert!(off.report.get("query_cache").is_none());
    assert_eq!(atom_statuses(&off), atom_statuses(&cold));
    assert_eq!(atom_statuses(&cold), atom_statuses(&warm));
    assert!(cache_root.exists(), "cache-on runs should persist markers");
    assert!(
        cold.report["query_cache"]["misses"].as_u64().unwrap_or(0) > 0,
        "cold run should miss and solve queries:\n{}",
        cold.text
    );
    assert!(
        cold.report["query_cache"]["stores"].as_u64().unwrap_or(0) > 0,
        "cold run should store Unsat queries:\n{}",
        cold.text
    );
    assert!(
        warm.report["query_cache"]["hits"].as_u64().unwrap_or(0) > 0,
        "warm run should hit the cache:\n{}",
        warm.text
    );
}

#[test]
fn postcondition_cache_hit_keeps_assertion_count_but_does_not_observe_timeout() {
    let source = r#"
atom identity(x: i64) -> i64
requires: true;
ensures: result == x;
body: x;
"#;
    let home = tempfile::tempdir().expect("create shared HOME");
    let run = || {
        let run = verify_with_artifacts(source, home.path(), Some("on"), None, true);
        assert_eq!(run.output.status.code(), Some(0), "{}", run.text);
        let only_entry = |path: &Path| {
            let entries: Vec<_> = fs::read_dir(path)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            assert_eq!(entries.len(), 1, "{}", path.display());
            entries.into_iter().next().unwrap()
        };
        let source_dir = only_entry(&run._dir.path().join("phases"));
        let atom_dir = only_entry(&source_dir);
        let phases: Value =
            serde_json::from_slice(&fs::read(atom_dir.join("phases.json")).unwrap()).unwrap();
        let costs = &phases["cost_report"]["obligations"];
        assert_eq!(costs.as_array().unwrap().len(), 1);
        (run.report["query_cache"].clone(), costs[0].clone())
    };
    let (cold_stats, cold_cost) = run();
    let (warm_stats, warm_cost) = run();
    assert_eq!(cold_stats["hits"], 0);
    assert_eq!(cold_stats["stores"], 1);
    assert_eq!(warm_stats["hits"], 1);
    assert_eq!(warm_stats["misses"], 0);
    assert!(cold_cost["count"].as_u64().is_some_and(|count| count > 0));
    assert_eq!(cold_cost["count"], warm_cost["count"]);
    assert_eq!(cold_cost["wall_time_timeout"], "not_timed_out");
    assert_eq!(warm_cost["wall_time_timeout"], "not_observed");
    assert_eq!(warm_cost["wall_time_timeout_reason"], "query_cache_reused");
    assert_eq!(warm_cost.get("unmeasured_reason"), Some(&Value::Null));
}

#[test]
fn recursive_sum_body_change_fails_in_the_same_verification_process() {
    let home = tempfile::tempdir().expect("create shared HOME");
    let source = format!(
        "{}\n{}",
        sum_atom("sum_correct", "arr[k]"),
        sum_atom("sum_wrong", "arr[k] + 1")
    );
    let run = verify(&source, home.path(), Some("1"), None);

    assert_atom_verified(&run, "sum_correct");
    assert_eq!(run.report["status"], "failed", "{}", run.text);
    assert_eq!(
        atom_certificate(&run, "sum_wrong")["status"],
        "failed",
        "the false sum postcondition must fail:\n{}",
        run.text
    );
    assert!(
        run.report["query_cache"]["stores"].as_u64().unwrap_or(0) > 0,
        "correct recursive-function query should warm the cache:\n{}",
        run.text
    );
}

#[test]
fn recursive_sum_body_change_fails_across_processes_sharing_home() {
    let home = tempfile::tempdir().expect("create shared HOME");
    let correct = verify(
        &sum_atom("sum_correct", "arr[k]"),
        home.path(),
        Some("on"),
        None,
    );
    assert_eq!(correct.report["status"], "success", "{}", correct.text);
    assert_atom_verified(&correct, "sum_correct");
    assert!(
        correct.report["query_cache"]["stores"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "correct recursive-function query should persist a cache entry:\n{}",
        correct.text
    );

    let wrong = verify(
        &sum_atom("sum_wrong", "arr[k] + 1"),
        home.path(),
        Some("on"),
        None,
    );
    assert_eq!(wrong.report["status"], "failed", "{}", wrong.text);
    assert_eq!(
        atom_certificate(&wrong, "sum_wrong")["status"],
        "failed",
        "the false sum postcondition must fail:\n{}",
        wrong.text
    );
    assert!(
        wrong.report["query_cache"]["misses"].as_u64().unwrap_or(0) > 0,
        "mutated sum must miss the cache instead of replaying stale Unsat:\n{}",
        wrong.text
    );
}

#[test]
fn mutated_fold_sum_fails_after_warming_with_the_correct_body() {
    let home = tempfile::tempdir().expect("create shared HOME");
    let correct_source = fold_sum_source();
    let correct = verify(&correct_source, home.path(), Some("on"), None);
    assert_eq!(correct.report["status"], "success", "{}", correct.text);
    assert_atom_verified(&correct, "fold_sum");
    assert!(
        correct.report["query_cache"]["stores"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "valid fold_sum must populate the query cache before mutation:\n{}",
        correct.text
    );

    let mutant = correct_source.replace("acc = acc + arr[i];", "acc = acc - arr[i];");
    assert_ne!(mutant, correct_source, "fold_sum mutation must apply");
    let incorrect = verify(&mutant, home.path(), Some("on"), None);
    assert_eq!(incorrect.report["status"], "failed", "{}", incorrect.text);
    assert_eq!(
        atom_certificate(&incorrect, "fold_sum")["status"],
        "failed",
        "the mutated fold_sum must fail:\n{}",
        incorrect.text
    );
    assert!(
        incorrect.report["query_cache"]["misses"]
            .as_u64()
            .unwrap_or(0)
            > 0,
        "mutated fold_sum must incur a cache miss after warming:\n{}",
        incorrect.text
    );
}

#[test]
fn unknown_call_precondition_is_not_replayed_as_unsat() {
    let home = tempfile::tempdir().expect("create shared HOME");
    for _ in 0..2 {
        let run = verify(UNKNOWN_DIRECT_CALL, home.path(), Some("1"), Some("50"));
        assert_ne!(
            atom_certificate(&run, "direct_caller")["status"],
            "verified",
            "{}",
            run.text
        );
        assert_ne!(run.report["status"], "success", "{}", run.text);
        assert_ne!(run.output.status.code(), Some(0), "{}", run.text);
        assert_eq!(
            run.report["query_cache"]["hits"].as_u64().unwrap_or(0),
            0,
            "Unknown query must never be served as a cache hit:\n{}",
            run.text
        );
        assert_eq!(
            run.report["query_cache"]["stores"].as_u64().unwrap_or(0),
            0,
            "Unknown query must never be stored in the query cache:\n{}",
            run.text
        );
        assert!(
            run.report["query_cache"]["misses"].as_u64().unwrap_or(0) > 0,
            "Unknown query must exercise the solver miss path:\n{}",
            run.text
        );
        assert!(
            run.report["diagnostics"]
                .as_array()
                .is_some_and(|diagnostics| diagnostics.iter().any(|diagnostic| {
                    diagnostic["message"].as_str().is_some_and(|message| {
                        message.contains("precondition")
                            && message.contains("could not be proven: solver returned unknown")
                    })
                })),
            "Unknown precondition must remain inconclusive:\n{}",
            run.text
        );
    }
}

#[test]
fn unset_cache_is_default_off_without_json_metrics_or_cache_files() {
    let home = tempfile::tempdir().expect("create isolated HOME");
    let run = verify(CACHE_EQUIVALENT_ATOMS, home.path(), None, None);
    assert_eq!(run.report["status"], "success", "{}", run.text);
    assert!(run.report.get("query_cache").is_none());
    assert!(
        !home.path().join(".mumei/query-cache").exists(),
        "default-off verification must not create cache files"
    );
}

#[test]
fn query_cache_oracle_non_vacuity_and_controls() {
    assert_validator_rejects_vacuous_reports();

    let off_home = tempfile::tempdir().expect("create cache-off HOME");
    let cache_home = tempfile::tempdir().expect("create cache-on HOME");

    let mut comparisons = 0u64;
    let mut cache_hits = 0u64;
    let mut cache_invalidations = 0u64;
    let mut positive_controls_fired = 0u64;
    let mut negative_controls_rejected = 0u64;

    // Positive control 1: cache-off vs cold vs warm on equivalent verified atoms.
    let off = verify(CACHE_EQUIVALENT_ATOMS, off_home.path(), Some("0"), None);
    let cold = verify(CACHE_EQUIVALENT_ATOMS, cache_home.path(), Some("on"), None);
    let warm = verify(CACHE_EQUIVALENT_ATOMS, cache_home.path(), Some("on"), None);
    let off_statuses = atom_statuses(&off);
    let cold_statuses = atom_statuses(&cold);
    let warm_statuses = atom_statuses(&warm);
    assert_eq!(off_statuses, cold_statuses);
    assert_eq!(cold_statuses, warm_statuses);
    assert!(off.report.get("query_cache").is_none());
    assert!(cold.report["query_cache"]["misses"].as_u64().unwrap_or(0) > 0);
    assert!(cold.report["query_cache"]["stores"].as_u64().unwrap_or(0) > 0);
    let warm_hits = warm.report["query_cache"]["hits"].as_u64().unwrap_or(0);
    assert!(warm_hits > 0, "warm run must register at least one hit");
    comparisons += off_statuses.len() as u64;
    cache_hits += warm_hits;
    positive_controls_fired += off_statuses
        .iter()
        .filter(|s| s.as_str() == "verified")
        .count() as u64;

    // Negative control + invalidation 1: same atom name mutated after warming.
    let sum_home = tempfile::tempdir().expect("create sum invalidation HOME");
    let sum_valid = verify(
        &sum_atom("sum_oracle", "arr[k]"),
        sum_home.path(),
        Some("on"),
        None,
    );
    assert_atom_verified(&sum_valid, "sum_oracle");
    assert!(
        sum_valid.report["query_cache"]["stores"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    positive_controls_fired += 1;
    comparisons += 1;

    let sum_invalid = verify(
        &sum_atom("sum_oracle", "arr[k] + 1"),
        sum_home.path(),
        Some("on"),
        None,
    );
    assert_eq!(
        atom_certificate(&sum_invalid, "sum_oracle")["status"],
        "failed"
    );
    assert!(
        sum_invalid.report["query_cache"]["misses"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    comparisons += 1;
    cache_invalidations += 1;
    negative_controls_rejected += 1;

    // Negative control + invalidation 2: mutated fold_sum after warming.
    let fold_home = tempfile::tempdir().expect("create fold invalidation HOME");
    let fold_src = fold_sum_source();
    let fold_valid = verify(&fold_src, fold_home.path(), Some("on"), None);
    assert_atom_verified(&fold_valid, "fold_sum");
    assert!(
        fold_valid.report["query_cache"]["stores"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    positive_controls_fired += 1;
    comparisons += 1;

    let fold_mut = fold_src.replace("acc = acc + arr[i];", "acc = acc - arr[i];");
    assert_ne!(fold_mut, fold_src);
    let fold_invalid = verify(&fold_mut, fold_home.path(), Some("on"), None);
    assert_eq!(
        atom_certificate(&fold_invalid, "fold_sum")["status"],
        "failed"
    );
    assert!(
        fold_invalid.report["query_cache"]["misses"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    comparisons += 1;
    cache_invalidations += 1;
    negative_controls_rejected += 1;

    let report = OracleNonVacuityReport {
        oracle_name: "query_cache",
        comparisons,
        cache_hits,
        cache_invalidations,
        positive_controls_fired,
        negative_controls_rejected,
        not_covered: &[
            "parallel_multi_worker_chaos_schedule",
            "cross_z3_version_query_cache_migration",
            "lean_escalation_lane",
            "full_stdlib_fast_reference_differential",
        ],
    };
    let summary = report.assert_non_vacuous(&OracleRequirements::cache_oracle());
    assert!(summary.contains("query_cache:"));
    assert!(summary.contains("not_covered=["));
}
