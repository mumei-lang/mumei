#[allow(dead_code)]
mod common;

use common::{OracleNonVacuityReport, OracleRequirements};
use mumei_core::proof_cert::ProofCertificate;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

const TIMEOUT_MS: &str = "5000";
const NOT_COVERED: &[&str] = &[
    "options: --proof-store, --allow-lean-verified, --escalate-lean, --strict-imports, --cross-spec-verify, non-default solver profiles and resource limits",
    "lanes: project/import cache reuse, proof-store reuse, Lean, agent orchestration, code generation",
    "inputs: full std/examples sweep, solver timeout/unknown cases, cross-version cache reuse",
    "outputs: raw certificate/SMT bytes, counterexample model values, wall-clock timing",
];

fn coverage_scope_line() -> String {
    let scope: BTreeMap<_, Vec<_>> = NOT_COVERED
        .iter()
        .map(|entry| {
            let (category, items) = entry.split_once(": ").expect("labeled coverage category");
            (category, items.split(", ").collect())
        })
        .collect();
    format!(
        "fast_reference_not_covered={}",
        serde_json::to_string(&scope).expect("serialize coverage scope")
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Verdict {
    exit_code: i32,
    status: String,
    outcome_class: String,
    atoms: BTreeMap<String, (String, String)>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Failure {
    atom: String,
    code: String,
    failure_type: Option<String>,
    violation_type: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Classification {
    failure_type: Option<String>,
    violation_type: Option<String>,
    diagnostics: Vec<Failure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ArtifactIdentity {
    format_version: String,
    policy_version: u32,
    atoms: BTreeMap<String, (String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Observation {
    verdict: Verdict,
    classification: Classification,
    artifact: ArtifactIdentity,
}

impl Observation {
    fn compare(&self, fast: &Self) -> Result<u64, &'static str> {
        if self.verdict != fast.verdict {
            return Err("verdict");
        }
        if self.classification != fast.classification {
            return Err("failure classification");
        }
        if self.artifact != fast.artifact {
            return Err("normalized artifact identity");
        }
        Ok(self.artifact.atoms.len() as u64)
    }
}

#[derive(Deserialize)]
struct PhaseTrace {
    atom: String,
    partial: bool,
    cost_report: CostReport,
}

#[derive(Deserialize)]
struct CostReport {
    obligations: Vec<Obligation>,
}

#[derive(Deserialize)]
struct Obligation {
    #[serde(flatten)]
    cost: StableCost,
    wall_time_timeout_reason: Option<String>,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
struct StableCost {
    clause: String,
    count: Option<u64>,
    unmeasured_reason: Option<String>,
}

struct Run {
    observation: Observation,
    costs: BTreeMap<String, Vec<StableCost>>,
    ensures_hits: u64,
    cache: Option<Value>,
}

fn run_verify(input: &Path, cwd: &Path, home: &Path, cache_mode: &str) -> Run {
    fs::create_dir(cwd).unwrap();
    let certificate_path = cwd.join("proof.json");
    let phases = cwd.join("phases");
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    // Do not inherit verifier overrides or user configuration. Fresh working directories
    // isolate the project cache, while cold and warm runs share only the temporary home.
    command.env_clear();
    for name in [
        "PATH",
        "LD_LIBRARY_PATH",
        "DYLD_LIBRARY_PATH",
        "SYSTEMROOT",
        "TMPDIR",
        "TEMP",
        "TMP",
    ] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    let output = command
        .current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("MUMEI_QUERY_CACHE", cache_mode)
        .args(["verify", "--json", "--proof-cert", "--output"])
        .arg(&certificate_path)
        .arg("--report-dir")
        .arg(cwd.join("reports"))
        .arg("--keep-phase-artifacts")
        .arg(&phases)
        .args([
            "--solver-timeout",
            TIMEOUT_MS,
            "--cache-scope",
            "global",
            "--disable-execution-log",
        ])
        .arg(input)
        .output()
        .expect("run verification");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{} cache={cache_mode}: invalid verification JSON ({error}); stderr: {}",
            input.display(),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let exit_code = output.status.code().expect("verify exited normally");
    assert_eq!(report["exit_code"], exit_code);
    let certificate: ProofCertificate =
        serde_json::from_slice(&fs::read(certificate_path).expect("read proof certificate"))
            .expect("parse proof certificate");
    let mut diagnostics: Vec<Failure> = report["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .iter()
        .filter(|diagnostic| diagnostic["severity"] == "error")
        .map(|diagnostic| serde_json::from_value(diagnostic.clone()).expect("failure diagnostic"))
        .collect();
    diagnostics.sort_unstable();
    let mut verdict = Verdict {
        exit_code,
        status: report["status"].as_str().expect("run status").into(),
        outcome_class: report["outcome_class"]
            .as_str()
            .expect("outcome class")
            .into(),
        atoms: BTreeMap::new(),
    };
    // The whole certificate checksum includes timestamps and output provenance.
    // Compare the stable, dependency-aware identifiers keyed by atom instead.
    let mut artifact = ArtifactIdentity {
        format_version: certificate.version,
        policy_version: certificate.verifier_policy_version,
        atoms: BTreeMap::new(),
    };
    let mut costs = BTreeMap::new();
    let mut ensures_hits = 0;
    for source in fs::read_dir(phases).expect("read phase artifacts") {
        for atom in fs::read_dir(source.unwrap().path()).expect("read source's phase artifacts") {
            let trace: PhaseTrace = serde_json::from_slice(
                &fs::read(atom.unwrap().path().join("phases.json")).expect("read phase trace"),
            )
            .expect("parse phase trace");
            assert!(!trace.partial, "partial trace for {}", trace.atom);
            let obligations = trace
                .cost_report
                .obligations
                .into_iter()
                .map(|obligation| {
                    if obligation.wall_time_timeout_reason.as_deref() == Some("query_cache_reused")
                    {
                        assert!(obligation.cost.count.is_some_and(|count| count > 0));
                        ensures_hits += 1;
                    }
                    obligation.cost
                })
                .collect();
            assert!(costs.insert(trace.atom, obligations).is_none());
        }
    }
    for atom in certificate.atoms {
        assert!(!atom.reused_from_store && atom.verification_reuse.is_none());
        assert!(verdict
            .atoms
            .insert(atom.name.clone(), (atom.status, atom.z3_check_result))
            .is_none());
        assert!(!atom.content_hash.is_empty() && !atom.proof_hash.is_empty());
        assert!(artifact
            .atoms
            .insert(atom.name, (atom.content_hash, atom.proof_hash))
            .is_none());
    }
    assert!(
        costs.keys().eq(verdict.atoms.keys()),
        "missing atom phase traces"
    );
    Run {
        observation: Observation {
            verdict,
            classification: Classification {
                failure_type: report["failure_type"].as_str().map(str::to_owned),
                violation_type: report["violation_type"].as_str().map(str::to_owned),
                diagnostics,
            },
            artifact,
        },
        costs,
        ensures_hits,
        cache: report.get("query_cache").cloned(),
    }
}

#[test]
fn warm_query_cache_matches_uncached_reference() {
    let mut coverage = OracleNonVacuityReport {
        oracle_name: "query_cache_fast_reference",
        comparisons: 0,
        cache_hits: 0,
        cache_invalidations: 0,
        positive_controls_fired: 0,
        negative_controls_rejected: 0,
        not_covered: NOT_COVERED,
    };
    for (fixture, atom_count, failure) in [
        ("std/core_ranges.mm", 4, None),
        ("std/core_guards.mm", 4, None),
        ("std/stack.mm", 5, None),
        ("examples/diagnostic_fixes/refuted/fixed.mm", 1, None),
        (
            "examples/diagnostic_fixes/refuted/broken.mm",
            1,
            Some("postcondition_violated"),
        ),
    ] {
        let dir = tempfile::tempdir().expect("create isolated fixture directory");
        let root = dir.path();
        let input = root.join(Path::new(fixture).file_name().unwrap());
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join(fixture), &input).unwrap();
        let home = root.join("home");
        fs::create_dir(&home).unwrap();

        let reference = run_verify(&input, &root.join("reference"), &home, "0");
        let cold = run_verify(&input, &root.join("cold"), &home, "1");
        let fast = run_verify(&input, &root.join("fast"), &home, "1");
        assert!(
            reference.cache.is_none(),
            "{fixture}: reference cache enabled"
        );
        assert_eq!(
            reference.ensures_hits, 0,
            "{fixture}: reference reused a query"
        );
        let cold_cache = cold.cache.as_ref().expect("cold query cache enabled");
        let fast_cache = fast.cache.as_ref().expect("warm query cache enabled");
        assert!(
            cold_cache["stores"].as_u64().unwrap() > 0,
            "{fixture}: cold run did not populate the query cache"
        );
        let hits = fast_cache["hits"].as_u64().unwrap();
        assert!(
            hits > cold_cache["hits"].as_u64().unwrap(),
            "{fixture}: the warm run did not hit more than the cold run"
        );
        // Rejected postconditions require a SAT result, which this cache never stores.
        if failure.is_none() {
            assert!(
                fast.ensures_hits > cold.ensures_hits,
                "{fixture}: no additional postcondition query cache hit in cost reports"
            );
        } else {
            assert_eq!(
                fast.ensures_hits, 0,
                "{fixture}: refuted postcondition reused"
            );
            assert!(
                fast_cache["misses"].as_u64().unwrap() > 0,
                "{fixture}: no cache miss in the refuted example"
            );
        }
        let actual = &fast.observation;
        let expected = &reference.observation;
        assert_eq!(
            expected.verdict.exit_code,
            i32::from(failure.is_some()),
            "{fixture}"
        );
        assert!(
            expected
                .verdict
                .atoms
                .values()
                .all(|(status, solver_result)| {
                    if failure.is_some() {
                        status == "failed" && solver_result == "sat"
                    } else {
                        status == "verified" && solver_result == "unsat"
                    }
                }),
            "{fixture}: unexpected per-atom verdict {:?}",
            expected.verdict
        );
        assert_eq!(
            expected.classification.failure_type.as_deref(),
            failure,
            "{fixture}"
        );
        if let Some(failure) = failure {
            assert!(
                expected
                    .classification
                    .diagnostics
                    .iter()
                    .any(|diagnostic| { diagnostic.failure_type.as_deref() == Some(failure) }),
                "{fixture}: missing per-atom failure classification"
            );
        } else {
            assert!(expected.classification.diagnostics.is_empty(), "{fixture}");
            coverage.positive_controls_fired += 1;
        }
        let comparisons = expected.compare(actual).unwrap_or_else(|field| {
            panic!("{fixture}: {field} diverged\nreference: {expected:?}\nfast: {actual:?}")
        });
        assert_eq!(comparisons, atom_count, "{fixture}: incomplete comparison");
        assert_eq!(
            reference.costs, fast.costs,
            "{fixture}: postcondition cost changed"
        );
        coverage.comparisons += comparisons;
        coverage.cache_hits += hits;
        eprintln!(
            "{fixture}: compared={comparisons} query_cache_hits={hits} ensures_hits={}",
            fast.ensures_hits
        );

        // Mutate only the in-memory observations so each control checks a different
        // comparison without changing the two runs' inputs, certificates, or cache.
        if failure.is_some() {
            let mut changed = actual.clone();
            changed.verdict.exit_code = 0;
            assert_eq!(expected.compare(&changed), Err("verdict"));
            let mut changed = actual.clone();
            changed.classification.diagnostics[0].failure_type = Some("requires_unsat".into());
            assert_eq!(expected.compare(&changed), Err("failure classification"));
            let mut changed = actual.clone();
            changed.artifact.atoms.values_mut().next().unwrap().1 = "different-proof".into();
            assert_eq!(
                expected.compare(&changed),
                Err("normalized artifact identity")
            );
            coverage.negative_controls_rejected += 3;
        }
    }
    eprintln!(
        "verify --cache-scope global --solver-timeout {TIMEOUT_MS} --disable-execution-log; MUMEI_QUERY_CACHE=0 (reference), 1 (cold then warm)"
    );
    coverage.assert_non_vacuous(&OracleRequirements {
        // Cache invalidation is checked by the existing cache oracle, not by this comparison.
        require_cache_invalidations: false,
        ..OracleRequirements::cache_oracle()
    });
    eprintln!("{}", coverage_scope_line());
}

#[test]
fn fast_reference_coverage_output_names_options_and_lanes() {
    let line = coverage_scope_line();
    let payload = line.strip_prefix("fast_reference_not_covered=").unwrap();
    let report: Value = serde_json::from_str(payload).unwrap();
    for category in ["options", "lanes", "inputs", "outputs"] {
        let entries = report[category].as_array().expect("coverage category");
        assert!(
            !entries.is_empty(),
            "missing coverage entries for {category}"
        );
        assert!(entries
            .iter()
            .all(|entry| entry.as_str().is_some_and(|text| !text.trim().is_empty())));
    }
    assert!(report["options"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("--escalate-lean")));
    assert!(report["lanes"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("agent orchestration")));
}
