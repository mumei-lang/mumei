use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

const VERIFIED: &str = r#"
atom inc(x: i64) -> i64
requires: true;
ensures: result == x + 1;
body: { x + 1 };
"#;

const FAILED: &str = r#"
atom bad(x: i64) -> i64
requires: true;
ensures: result < x;
body: { x + 1 };
"#;

const VACUOUS: &str = r#"
trusted atom conditional(x: i64) -> i64
requires: true;
ensures: (x != 5 || result == 0) && (x != 5 || result == 1);
body: 0;

atom caller(x: i64) -> i64
requires: x == 5;
ensures: result >= 0;
body: conditional(x);
"#;

const UNKNOWN: &str = r#"
atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { 0 };
"#;

const COVER: &str = r#"
atom abs_val(x: i64) -> i64
requires: x > -1000 && x < 1000;
ensures: result >= 0;
cover "zero": result == 0;
body: if x < 0 { 0 - x } else { x };
"#;

const COST_FIXTURE: &str = r#"
atom inc(x: i64) -> i64
requires: x >= 0 && x < 100;
ensures assume: result <= 90;
ensures: result > x && result >= 1;
body: { x + 1 };
"#;

fn temp_dir(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!(
        "mumei_phase_artifacts_{name}_{}_{}",
        std::process::id(),
        nonce
    ));
    std::fs::create_dir_all(&directory).expect("create temp directory");
    directory
}

fn run_verify(
    input: &Path,
    cwd: &Path,
    report_dir: &Path,
    phase_dir: Option<&Path>,
    json: bool,
    solver_timeout: Option<u64>,
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("verify")
        .arg(input)
        .arg("--cache-scope")
        .arg("global")
        .arg("--disable-spurious-detection")
        .arg("--report-dir")
        .arg(report_dir);
    if json {
        command.arg("--json");
    }
    if let Some(timeout) = solver_timeout {
        command.arg("--solver-timeout").arg(timeout.to_string());
    }
    if let Some(phase_dir) = phase_dir {
        command.arg("--keep-phase-artifacts").arg(phase_dir);
    }
    command.current_dir(cwd).output().expect("run mumei verify")
}

fn sanitize_path(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "_".to_string()
    } else {
        sanitized
    }
}

fn find_artifact_component(parent: &Path, value: &str) -> PathBuf {
    let prefix = format!("{}-", sanitize_path(value));
    let matches = std::fs::read_dir(parent)
        .expect("read artifact directory")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_dir()))
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .strip_prefix(&prefix)
                .is_some_and(|hash| {
                    hash.len() == 8
                        && hash
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
        })
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    assert_eq!(
        matches.len(),
        1,
        "expected one artifact component for {value}"
    );
    matches[0].clone()
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read JSON artifact"))
        .expect("parse JSON artifact")
}

fn compare_flagged_and_unflagged(
    root: &Path,
    name: &str,
    source: &str,
    solver_timeout: Option<u64>,
) -> PathBuf {
    let input = root.join(format!("{name}.mm"));
    std::fs::write(&input, source).expect("write verification fixture");
    let baseline_cwd = root.join(format!("{name}_baseline"));
    let flagged_cwd = root.join(format!("{name}_flagged"));
    let baseline_reports = baseline_cwd.join("reports");
    let flagged_reports = flagged_cwd.join("reports");
    let phase_dir = flagged_cwd.join("phase_artifacts");
    std::fs::create_dir_all(&baseline_cwd).expect("create baseline cwd");
    std::fs::create_dir_all(&flagged_cwd).expect("create flagged cwd");

    let baseline = run_verify(
        &input,
        &baseline_cwd,
        &baseline_reports,
        None,
        true,
        solver_timeout,
    );
    let flagged = run_verify(
        &input,
        &flagged_cwd,
        &flagged_reports,
        Some(&phase_dir),
        true,
        solver_timeout,
    );
    assert_eq!(baseline.status.code(), flagged.status.code());
    assert_eq!(baseline.stdout, flagged.stdout);
    assert_eq!(
        std::fs::read(baseline_reports.join("report.json")).ok(),
        std::fs::read(flagged_reports.join("report.json")).ok()
    );
    phase_dir
}

#[test]
fn phase_capture_preserves_verification_outputs_and_records_queries() {
    let root = temp_dir("comparison");
    for (name, source, timeout) in [
        ("verified", VERIFIED, None),
        ("failed", FAILED, None),
        ("vacuous", VACUOUS, None),
        ("unknown", UNKNOWN, Some(50)),
        ("cover", COVER, None),
    ] {
        let phase_dir = compare_flagged_and_unflagged(&root, name, source, timeout);
        let atom_name = match name {
            "verified" => "inc",
            "failed" => "bad",
            "vacuous" => "caller",
            "unknown" => "fermat3",
            "cover" => "abs_val",
            _ => unreachable!(),
        };
        let source_path = root.join(format!("{name}.mm"));
        let source_dir =
            find_artifact_component(&phase_dir, source_path.to_string_lossy().as_ref());
        let atom_dir = find_artifact_component(&source_dir, atom_name);
        let phases_json = read_json(&atom_dir.join("phases.json"));
        assert_eq!(phases_json["version"], 1);
        assert_eq!(phases_json["atom"], atom_name);
        assert_eq!(
            phases_json["source_file"],
            source_path.to_string_lossy().as_ref()
        );
        let phases = phases_json["phases"].as_array().expect("phase array");
        let mut previous_index = None;
        for phase in phases {
            let name = phase["phase"].as_str().expect("phase name");
            let index = mumei_core::verification::PHASE_CONTRACTS
                .iter()
                .position(|contract| contract.name == name)
                .unwrap_or_else(|| panic!("phase is not in PHASE_CONTRACTS: {name}"));
            assert!(previous_index.is_none_or(|previous| index >= previous));
            previous_index = Some(index);
            for query in phase["queries"].as_array().expect("phase queries") {
                let query_file = atom_dir.join(query["file"].as_str().unwrap());
                assert!(
                    query_file.exists(),
                    "missing query file {}",
                    query_file.display()
                );
            }
        }
        if name == "failed" {
            assert!(matches!(
                phases.last().unwrap()["result"].as_str(),
                Some("failed" | "aborted" | "unknown")
            ));
        }
        let query_files = std::fs::read_dir(&atom_dir)
            .expect("read atom artifact directory")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "smt2")
            })
            .collect::<Vec<_>>();
        assert!(!query_files.is_empty(), "no SMT-LIB queries for {name}");
        assert!(query_files.iter().any(|path| {
            std::fs::read_to_string(path).is_ok_and(|query| {
                query.contains("(assert") && query.trim_end().ends_with("(check-sat)")
            })
        }));
    }
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn postcondition_costs_match_across_fresh_runs() {
    let root = temp_dir("cost");
    let input = root.join("cost.mm");
    std::fs::write(&input, COST_FIXTURE).expect("write cost fixture");
    let run = |name: &str| {
        let cwd = root.join(name);
        std::fs::create_dir(&cwd).expect("create fresh cache directory");
        let artifacts = cwd.join("artifacts");
        let output = run_verify(
            &input,
            &cwd,
            &cwd.join("reports"),
            Some(&artifacts),
            true,
            None,
        );
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
        let atom_dir = find_artifact_component(&source_dir, "inc");
        let trace = read_json(&atom_dir.join("phases.json"));
        assert_eq!(trace["outcome"], "verified");
        trace["cost_report"].clone()
    };
    let first = run("first");
    assert_eq!(first, run("second"));
    assert_eq!(first["phase"], "Phase 5: ensures verification");
    assert_eq!(first["metric"], "primary_query_assertions");
    assert_eq!(first["unit"], "smt_assertion");
    assert_eq!(first.get("unmeasured_reason"), Some(&Value::Null));
    let obligations = first["obligations"].as_array().unwrap();
    assert_eq!(obligations.len(), 3);
    assert_eq!(
        obligations[0],
        serde_json::json!({
            "clause": "result <= 90",
            "count": null,
            "unmeasured_reason": "assumed",
            "wall_time_timeout": "not_checked",
        })
    );
    for (obligation, clause) in obligations[1..].iter().zip(["result > x", "result >= 1"]) {
        assert_eq!(obligation["clause"], clause);
        assert!(obligation["count"].as_u64().is_some_and(|count| count >= 3));
        assert_eq!(obligation.get("unmeasured_reason"), Some(&Value::Null));
        assert_eq!(obligation["wall_time_timeout"], "not_timed_out");
    }
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn bounded_verify_reports_retry_and_ignores_warm_caches() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("bounded.mm");
    std::fs::write(&input, VERIFIED).unwrap();
    let run = |limit: Option<&str>, scenario: &str| {
        let dir = root.path().join(scenario);
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(root.path())
            .env("MUMEI_QUERY_CACHE", "1")
            .arg("verify")
            .arg(&input)
            .args(["--json", "--report-dir"])
            .arg(dir.join("reports"))
            .arg("--keep-phase-artifacts")
            .arg(dir.join("phases"))
            .args(
                limit
                    .into_iter()
                    .flat_map(|value| ["--verifier-resource-limit", value]),
            )
            .output()
            .unwrap();
        let json: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&output.stdout)));
        (output.status.code(), json, dir)
    };

    let (code, baseline, _) = run(None, "first");
    assert_eq!(code, Some(0), "{baseline:#}");
    assert!(baseline.get("verifier_resource").is_none());
    let (code, warm, _) = run(None, "warm");
    assert_eq!(code, Some(0), "{warm:#}");
    assert!(warm.get("verifier_resource").is_none());

    for (limit, expected_code, expected_outcome, retry) in [
        ("100000", 0, "success", false),
        ("1", 3, "inconclusive", true),
    ] {
        let (code, json, dir) = run(Some(limit), limit);
        assert_eq!(code, Some(expected_code), "{json:#}");
        assert_eq!(json["exit_code"], expected_code);
        assert_eq!(json["status"], expected_outcome, "{json:#}");
        let resource = &json["verifier_resource"];
        assert_eq!(resource["limit"], limit.parse::<u32>().unwrap());
        assert_eq!(resource["unknown_retry_fired"], retry);
        assert_eq!(resource["exhausted"], retry);
        let atom_resource = &resource["checks"]["inc"];
        assert_eq!(
            read_json(&dir.join("reports/report.json"))["verifier_resource"],
            *atom_resource
        );
        let source_dir = find_artifact_component(&dir.join("phases"), input.to_str().unwrap());
        let atom_dir = find_artifact_component(&source_dir, "inc");
        let trace = read_json(&atom_dir.join("phases.json"));
        assert_eq!(trace["verifier_resource"], *atom_resource);
        assert!(trace["cost_report"].is_object());
        if retry {
            assert_eq!(json["outcome_class"], "resource_limit", "{json:#}");
            assert_eq!(
                trace["cost_report"]["unmeasured_reason"],
                "phase_not_reached"
            );
        } else {
            assert_eq!(
                trace["cost_report"]["obligations"][0]["wall_time_timeout"],
                "not_timed_out"
            );
        }
    }

    let (code, still_warm, _) = run(None, "still-warm");
    assert_eq!(code, Some(0));
    assert_eq!(warm, still_warm);
}

#[test]
fn bounded_verify_can_exhaust_resources_after_spec_validation() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("aggregation.mm");
    std::fs::write(
        &input,
        include_str!("../examples/contract_patterns/aggregation.mm"),
    )
    .unwrap();
    let artifacts = root.path().join("phases");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .arg("verify")
        .arg(&input)
        .args([
            "--json",
            "--verifier-resource-limit",
            "220",
            "--keep-phase-artifacts",
        ])
        .arg(&artifacts)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
    let atom_dir = find_artifact_component(&source_dir, "sum_prefix");
    let trace = read_json(&atom_dir.join("phases.json"));
    assert_eq!(trace["verifier_resource"]["exhausted"], true);
    assert_eq!(trace["verifier_resource"]["unknown_retry_fired"], true);
    let phases = trace["phases"].as_array().unwrap();
    assert!(phases.iter().any(|phase| {
        phase["phase"] == "Phase 0a: spec validation" && phase["result"] == "passed"
    }));
    assert!(phases.iter().any(|phase| {
        phase["phase"] == "Phase 5: ensures verification"
            && phase["queries"]
                .as_array()
                .unwrap()
                .iter()
                .any(|query| query["result"] == "unknown")
    }));
}

#[test]
fn bounded_verify_preserves_counterexample_when_auxiliary_query_exhausts_resources() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("cubic.mm");
    std::fs::write(
        &input,
        r#"
atom cubic(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: result == 0;
body: { x * x * x + y * y * y - z * z * z };
"#,
    )
    .unwrap();
    let reports = root.path().join("reports");
    let artifacts = root.path().join("phases");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .arg("verify")
        .arg(&input)
        .args([
            "--json",
            "--verifier-resource-limit",
            "10000",
            "--report-dir",
        ])
        .arg(&reports)
        .arg("--keep-phase-artifacts")
        .arg(&artifacts)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let report = read_json(&reports.join("report.json"));
    assert_eq!(json["exit_code"], 1);
    assert_eq!(json["status"], "failed");
    assert_eq!(report["status"], "failed");
    assert_eq!(json["failure_type"], "postcondition_violated");
    assert_eq!(report["failure_type"], json["failure_type"]);
    let counterexample = &json["counterexample"];
    for parameter in ["x", "y", "z"] {
        assert!(counterexample[parameter].is_string(), "{json:#}");
    }
    assert_eq!(report["counterexample"], *counterexample);
    let resource = serde_json::json!({
        "limit": 10000,
        "exhausted": true,
        "unknown_retry_fired": false
    });
    assert_eq!(json["verifier_resource"]["exhausted"], true);
    assert_eq!(json["verifier_resource"]["checks"]["cubic"], resource);
    assert_eq!(report["verifier_resource"], resource);

    let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
    let atom_dir = find_artifact_component(&source_dir, "cubic");
    let trace = read_json(&atom_dir.join("phases.json"));
    let phases = trace["phases"].as_array().unwrap();
    assert!(phases.iter().any(|phase| {
        phase["phase"] == "Phase 0a: spec validation" && phase["result"] == "passed"
    }));
    let ensures = phases
        .iter()
        .find(|phase| phase["phase"] == "Phase 5: ensures verification")
        .unwrap();
    let all_query_results = phases
        .iter()
        .filter_map(|phase| phase["queries"].as_array())
        .flatten()
        .filter(|query| query["result"] == "unknown")
        .count();
    assert_eq!(all_query_results, 1, "{trace:#}");
    // The negated postcondition finds a model before the follow-up check
    // asks whether the postcondition itself can hold.
    let queries = ensures["queries"].as_array().unwrap();
    assert_eq!(queries.len(), 2, "{ensures:#}");
    assert_eq!(queries[0]["result"], "sat");
    assert_eq!(queries[1]["result"], "unknown");
}

#[test]
fn bounded_certificate_does_not_claim_exhausted_spec_is_satisfiable() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("bounded.mm");
    let certificate = root.path().join("bounded.proof.json");
    std::fs::write(&input, VERIFIED).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .env("MUMEI_QUERY_CACHE", "1")
        .arg("verify")
        .arg(&input)
        .args([
            "--json",
            "--verifier-resource-limit",
            "1",
            "--proof-cert",
            "--output",
        ])
        .arg(&certificate)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let cert = read_json(&certificate);
    assert_eq!(cert["atoms"][0]["z3_check_result"], "resource_limit");
    assert!(cert["atoms"][0]["spec_validation_result"].is_null());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["verifier_resource"]["certificate_spec_validation"],
        serde_json::json!({"limit": 1, "exhausted": true, "unknown_retry_fired": true})
    );
}

const CUBIC_LAW: &str = r#"
trait Cubic {
    fn f(a: Self, b: Self, c: Self) -> bool;
    law fermat: f(x, y, z) == true;
}

impl Cubic for i64 {
    fn f(a: i64, b: i64, c: i64) -> bool { a <= 0 || b <= 0 || c <= 0 || a * a * a + b * b * b != c * c * c }
}
"#;

#[test]
fn bounded_trait_law_writes_an_inconclusive_report() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("law.mm");
    std::fs::write(&input, CUBIC_LAW).unwrap();
    let reports = root.path().join("reports");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .arg("verify")
        .arg(&input)
        .args(["--json", "--verifier-resource-limit", "1", "--report-dir"])
        .arg(&reports)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "inconclusive");
    assert_eq!(json["exit_code"], 3);
    assert_eq!(json["outcome_class"], "resource_limit");
    let report = read_json(&reports.join("report.json"));
    assert_eq!(report["status"], "inconclusive");
    assert_eq!(report["failure_type"], "resource_limit");
    assert_eq!(
        json["verifier_resource"]["checks"]["impl Cubic for i64"],
        report["verifier_resource"]
    );
    assert_eq!(
        report["verifier_resource"],
        serde_json::json!({"limit": 1, "exhausted": true, "unknown_retry_fired": false})
    );
}

#[test]
fn bounded_trait_law_exhaustion_preserves_prior_counterexample() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("rejected_then_exhausted.mm");
    std::fs::write(&input, format!("{FAILED}{CUBIC_LAW}")).unwrap();
    let reports = root.path().join("reports");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(root.path())
        .arg("verify")
        .arg(&input)
        .args(["--json", "--verifier-resource-limit", "500", "--report-dir"])
        .arg(&reports)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["exit_code"], 1);
    assert_eq!(
        json["verifier_resource"]["checks"]["impl Cubic for i64"]["exhausted"],
        true
    );
    for report in [json, read_json(&reports.join("report.json"))] {
        assert_eq!(report["status"], "failed");
        assert_eq!(report["atom"], "bad");
        assert_eq!(report["failure_type"], "postcondition_violated");
        assert!(report["counterexample"]["x"].is_string(), "{report:#}");
    }
}

#[test]
fn bounded_trait_law_exhaustion_does_not_restore_a_stale_counterexample() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("changed.mm");
    let reports = root.path().join("reports");
    let verify = || {
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(root.path())
            .arg("verify")
            .arg(&input)
            .args(["--json", "--verifier-resource-limit", "500", "--report-dir"])
            .arg(&reports)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    std::fs::write(&input, FAILED).unwrap();
    assert!(verify()["counterexample"]["x"].is_string());
    let report_path = reports.join("report.json");
    assert!(read_json(&report_path)["counterexample"]["x"].is_string());

    let missing_method = r#"
trait Required {
    fn missing(a: Self) -> Self;
}
impl Required for i64 {}
"#;
    std::fs::write(&input, format!("{missing_method}{CUBIC_LAW}")).unwrap();
    let json = verify();
    assert_eq!(json["status"], "failed");
    assert_eq!(json["exit_code"], 1);
    assert_eq!(
        json["verifier_resource"]["checks"]["impl Cubic for i64"]["exhausted"],
        true
    );
    assert!(
        json["structured_feedback"]
            .to_string()
            .contains("missing method 'missing'"),
        "{json:#}"
    );
    assert!(json.get("counterexample").is_none(), "{json:#}");
    let report = read_json(&report_path);
    assert_eq!(report["atom"], "impl Cubic for i64");
    assert_eq!(report["status"], "inconclusive");
    assert_eq!(report["failure_type"], "resource_limit");
    assert!(report.get("counterexample").is_none(), "{report:#}");
}

#[test]
fn verifier_resource_limit_rejects_invalid_values_and_is_not_an_evidence_flag_alias() {
    for args in [
        &["--verifier-resource-limit", "0"][..],
        &["--verifier-resource-limit", "4294967296"],
        &["--verifier-resource-limit", "not-a-number"],
        &["--solver-resource-limit", "1000"],
        &[
            "--solver-resource-limit",
            "1000",
            "--verifier-resource-limit",
            "1000",
        ],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .args(["verify", "unused.mm"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains(args[0]));
    }
}

#[test]
fn unchecked_postconditions_report_why_they_were_not_measured() {
    let root = temp_dir("unchecked_cost");
    for (name, source, exit_code, clause, reason) in [
        (
            "trivial",
            r#"
atom check(x: i64) -> i64
requires: true;
ensures: true && result == x;
body: { x };
"#,
            0,
            "true",
            "trivial",
        ),
        (
            "unsupported",
            r#"
atom check(x: i64, y: i64) -> i64
requires: x >= 0;
ensures: result == x ** y && result == x;
body: { x };
"#,
            3,
            "result == x ** y",
            "unsupported_clause",
        ),
    ] {
        let cwd = root.join(name);
        std::fs::create_dir(&cwd).expect("create fixture directory");
        let input = cwd.join("unchecked.mm");
        std::fs::write(&input, source).expect("write verification fixture");
        let artifacts = cwd.join("artifacts");
        let output = run_verify(
            &input,
            &cwd,
            &cwd.join("reports"),
            Some(&artifacts),
            true,
            None,
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(exit_code), "{stdout}");
        let report: Value = serde_json::from_str(&stdout).expect("parse verify JSON");
        assert_eq!(report["exit_code"], exit_code);

        let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
        let atom_dir = find_artifact_component(&source_dir, "check");
        let trace = read_json(&atom_dir.join("phases.json"));
        let obligations = trace["cost_report"]["obligations"].as_array().unwrap();
        assert_eq!(obligations.len(), 2);
        assert_eq!(
            obligations[0],
            serde_json::json!({
                "clause": clause,
                "count": null,
                "unmeasured_reason": reason,
                "wall_time_timeout": "not_checked",
            })
        );
        assert_eq!(obligations[1]["clause"], "result == x");
        assert!(obligations[1]["count"]
            .as_u64()
            .is_some_and(|count| count > 0));
        assert_eq!(obligations[1]["wall_time_timeout"], "not_timed_out");
    }
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn solitary_true_postconditions_do_not_create_cost_obligations() {
    let root = temp_dir("solitary_true_cost");
    let input = root.join("true.mm");
    let variants = [
        ("omitted", ""),
        ("bare", "ensures: true;"),
        ("wrapped", "ensures: (true);"),
        ("wrapped_twice", "ensures: ((true));"),
    ];
    let source: String = variants
        .iter()
        .map(|(name, ensures)| {
            format!("atom {name}(x: i64) -> i64\nrequires: true;\n{ensures}\nbody: {{ x }};\n\n")
        })
        .collect();
    std::fs::write(&input, source).expect("write verification fixture");
    let artifacts = root.join("artifacts");
    let output = run_verify(
        &input,
        &root,
        &root.join("reports"),
        Some(&artifacts),
        true,
        None,
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
    for (name, _) in variants {
        let atom_dir = find_artifact_component(&source_dir, name);
        let trace = read_json(&atom_dir.join("phases.json"));
        assert_eq!(trace["outcome"], "verified", "{name}");
        let cost = &trace["cost_report"];
        assert_eq!(cost.get("unmeasured_reason"), Some(&Value::Null), "{name}");
        assert_eq!(cost["obligations"], serde_json::json!([]), "{name}");
    }
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn trivial_postcondition_alongside_an_assumption_is_reported() {
    let root = temp_dir("assumed_and_trivial_cost");
    let input = root.join("assumed_and_trivial.mm");
    std::fs::write(
        &input,
        r#"
atom check(x: i64) -> i64
requires: true;
ensures assume: result >= 0;
ensures: (true);
body: { x };
"#,
    )
    .expect("write verification fixture");
    let artifacts = root.join("artifacts");
    let output = run_verify(
        &input,
        &root,
        &root.join("reports"),
        Some(&artifacts),
        true,
        None,
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    let report: Value = serde_json::from_str(&stdout).expect("parse verify JSON");
    assert_eq!(report["exit_code"], 0);

    let source_dir = find_artifact_component(&artifacts, input.to_str().unwrap());
    let atom_dir = find_artifact_component(&source_dir, "check");
    let trace = read_json(&atom_dir.join("phases.json"));
    assert_eq!(
        trace["cost_report"]["obligations"],
        serde_json::json!([
            {
                "clause": "result >= 0",
                "count": null,
                "unmeasured_reason": "assumed",
                "wall_time_timeout": "not_checked",
            },
            {
                "clause": "true",
                "count": null,
                "unmeasured_reason": "trivial",
                "wall_time_timeout": "not_checked",
            }
        ])
    );
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn cache_reuse_is_unchanged_and_cached_atoms_are_marked() {
    let root = temp_dir("cache");
    let input = root.join("cached.mm");
    std::fs::write(&input, VERIFIED).expect("write fixture");
    let cwd = root.join("cwd");
    let reports = cwd.join("reports");
    let phase_dir = cwd.join("phase_artifacts");
    std::fs::create_dir_all(&cwd).expect("create current directory");

    let first = run_verify(&input, &cwd, &reports, Some(&phase_dir), false, None);
    assert_eq!(first.status.code(), Some(0));
    let second = run_verify(&input, &cwd, &reports, None, false, None);
    assert_eq!(second.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&second.stdout).contains("skipped (unchanged, cached)"));
    let third = run_verify(&input, &cwd, &reports, Some(&phase_dir), false, None);
    assert_eq!(third.status.code(), Some(0));
    let source_dir = find_artifact_component(&phase_dir, input.to_string_lossy().as_ref());
    let atom_dir = find_artifact_component(&source_dir, "inc");
    let phases_json = read_json(&atom_dir.join("phases.json"));
    assert_eq!(phases_json["outcome"], "cached");
    assert_eq!(phases_json["phases"], serde_json::json!([]));
    assert_eq!(
        phases_json["cost_report"]["unmeasured_reason"],
        "cache_reused"
    );
    assert_eq!(
        phases_json["cost_report"]["obligations"],
        serde_json::json!([])
    );
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn artifact_write_failures_warn_without_changing_json_or_exit_code() {
    let root = temp_dir("write_failure");
    let input = root.join("write_failure.mm");
    std::fs::write(&input, VERIFIED).expect("write fixture");

    let discovery_cwd = root.join("discovery");
    let discovery_phase_dir = discovery_cwd.join("phase_artifacts");
    std::fs::create_dir_all(&discovery_cwd).expect("create discovery cwd");
    let discovery = run_verify(
        &input,
        &discovery_cwd,
        &discovery_cwd.join("reports"),
        Some(&discovery_phase_dir),
        false,
        None,
    );
    assert_eq!(discovery.status.code(), Some(0));
    let source_dir =
        find_artifact_component(&discovery_phase_dir, input.to_string_lossy().as_ref());
    let source_component = source_dir
        .file_name()
        .expect("source component")
        .to_os_string();

    let baseline_cwd = root.join("baseline");
    std::fs::create_dir_all(&baseline_cwd).expect("create baseline cwd");
    let baseline = run_verify(
        &input,
        &baseline_cwd,
        &baseline_cwd.join("reports"),
        None,
        true,
        None,
    );

    let blocked_cwd = root.join("blocked");
    let blocked_phase_dir = blocked_cwd.join("phase_artifacts");
    std::fs::create_dir_all(&blocked_phase_dir).expect("create blocked phase directory");
    std::fs::write(blocked_phase_dir.join(source_component), "blocked")
        .expect("block source component");
    let blocked = run_verify(
        &input,
        &blocked_cwd,
        &blocked_cwd.join("reports"),
        Some(&blocked_phase_dir),
        true,
        None,
    );

    assert_eq!(baseline.status.code(), Some(0));
    assert_eq!(baseline.status.code(), blocked.status.code());
    assert_eq!(baseline.stdout, blocked.stdout);
    let warning_lines = String::from_utf8_lossy(&blocked.stderr)
        .lines()
        .filter(|line| line.starts_with("warning: --keep-phase-artifacts: "))
        .map(str::to_string)
        .collect::<Vec<_>>();
    assert_eq!(warning_lines.len(), 1);
    assert!(warning_lines[0].contains("artifact write(s) failed (first: "));
    assert!(warning_lines[0].ends_with("); phase artifacts are incomplete"));
    std::fs::remove_dir_all(root).expect("remove fixture directory");
}

#[test]
fn artifact_enable_failure_preserves_internal_error_exit_code() {
    let root = temp_dir("enable_failure");
    let input = root.join("enable_failure.mm");
    std::fs::write(&input, VERIFIED).expect("write fixture");
    let cwd = root.join("cwd");
    std::fs::create_dir_all(&cwd).expect("create current directory");
    let regular_file_parent = root.join("regular_file_parent");
    std::fs::write(&regular_file_parent, "not a directory").expect("write blocking file");

    let output = run_verify(
        &input,
        &cwd,
        &cwd.join("reports"),
        Some(&regular_file_parent.join("artifacts")),
        false,
        None,
    );
    assert_eq!(output.status.code(), Some(5));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Failed to enable phase-artifact capture")
    );

    std::fs::remove_dir_all(root).expect("remove fixture directory");
}
