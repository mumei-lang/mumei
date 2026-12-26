use mumei_core::proof_cert::{
    refresh_certificate_integrity, status, LeanResultMetadata, ObligationBinding, ProofCertificate,
    SecondCheckerOutcome, SecondCheckerRefutation,
};
use mumei_core::verification;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fresh_dir(label: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mumei_claimbook_{label}_{}_{}_{}",
        std::process::id(),
        nonce,
        DIR_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create test directory");
    dir
}

fn copy_fixture(dir: &Path, fixture: &str, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture),
        &path,
    )
    .expect("copy fixture into isolated directory");
    path
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run mumei")
}

fn certify(dir: &Path, source: &Path) -> PathBuf {
    let output = run_in(
        dir,
        &[
            "verify",
            "--proof-cert",
            source.to_str().expect("source path is UTF-8"),
        ],
    );
    let cert = source.with_extension("proof.json");
    assert!(
        cert.exists(),
        "verify did not write the default certificate\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    cert
}

fn claims(dir: &Path, source: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .arg("claims")
        .arg(source)
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run mumei claims")
}

fn json_report(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("read claimbook JSON"))
        .expect("parse claimbook JSON")
}

fn matrix_row<'a>(matrix: &'a Value, subject: &str, claim: &str) -> &'a Value {
    matrix["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["subject"] == subject && row["claim"] == claim)
        .expect("matrix row")
}

#[test]
fn assurance_matrix_reports_current_stale_unknown_and_missing_evidence() {
    let dir = fresh_dir("assurance_matrix");
    let source = copy_fixture(&dir, "claimbook_upper_states.mm", "main.mm");
    let report = || {
        let output = claims(&dir, &source, &["--out-dir", "report"]);
        assert!(output.status.success(), "{output:?}");
        let matrix = json_report(&dir.join("report/claimbook.json"))["assurance_matrix"].clone();
        let markdown = std::fs::read_to_string(dir.join("report/CLAIMBOOK.md")).unwrap();
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert_eq!(matrix["schema"], "mumei.assurance-matrix/v1");
        for (state, count) in matrix["by_state"].as_object().unwrap() {
            assert!(markdown.contains(&format!("{state}={count}")));
            assert!(stdout.contains(&format!("{state}={count}")));
            assert_eq!(
                count.as_u64().unwrap() as usize,
                matrix["rows"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|row| row["state"] == *state)
                    .count()
            );
        }
        matrix
    };
    let proof_row = "source_to_solver_or_kernel_obligation";
    let matrix = report();
    assert_eq!(
        matrix_row(&matrix, "verified_value", proof_row)["state"],
        "unchecked"
    );
    assert_eq!(
        matrix_row(
            &matrix,
            "module",
            "native_executable_to_runtime_observation"
        )["state"],
        "unchecked"
    );

    certify(&dir, &source);
    let matrix = report();
    let verified = matrix_row(&matrix, "verified_value", proof_row);
    assert_eq!(verified["state"], "deductively_established");
    assert_eq!(
        verified["semantic_profile"]["semantic_model"]["integer_encoding"],
        "int"
    );
    assert_eq!(
        matrix_row(&matrix, "unsupported_semantics", proof_row)["state"],
        "unsupported"
    );
    assert_eq!(
        matrix_row(&matrix, "trusted_value", proof_row)["state"],
        "assumed"
    );

    let source_text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, source_text.replacen("body: x;", "body: x + 1;", 1)).unwrap();
    let matrix = report();
    let stale = matrix_row(&matrix, "verified_value", proof_row);
    assert_eq!(stale["state"], "stale");
    assert!(stale.get("semantic_profile").is_none());

    std::fs::write(
        &source,
        "atom increment(x: i64) -> i64 ensures: result == x + 1; body: x + 1;
         atom refuted(x: i64) -> i64 ensures: result == x; body: increment(x);",
    )
    .unwrap();
    let output = run_in(&dir, &["verify", "--proof-cert", "main.mm"]);
    assert!(!output.status.success(), "{output:?}");
    let matrix = report();
    assert_eq!(
        matrix_row(&matrix, "refuted", proof_row)["state"],
        "inconsistent"
    );
    assert_eq!(
        matrix_row(&matrix, "increment", proof_row)["state"],
        "deductively_established"
    );
    let output = claims(
        &dir,
        &source,
        &["--format", "md", "--out-dir", "markdown-only"],
    );
    assert!(output.status.success(), "{output:?}");
    let markdown_dir = dir.join("markdown-only");
    assert!(!markdown_dir.join("claimbook.json").exists());
    let markdown = std::fs::read_to_string(markdown_dir.join("CLAIMBOOK.md")).unwrap();
    let established = markdown
        .lines()
        .find(|line| line.starts_with("| increment | source_to_solver_or_kernel_obligation |"))
        .unwrap();
    assert!(established.contains("integer encoding: int"));
    assert!(established.contains("f64 model: exact_rational"));
    assert!(!markdown.contains("See the JSON matrix"));

    std::fs::write(
        &source,
        "atom increment(x: i64) -> i64 ensures: result == x + 1; body: x + 1;
         atom limited(x: i64) -> i64 ensures: result == x + 1; body: increment(x);",
    )
    .unwrap();
    let output = run_in(
        &dir,
        &[
            "verify",
            "--proof-cert",
            "--verifier-resource-limit",
            "1",
            "main.mm",
        ],
    );
    assert!(!output.status.success(), "{output:?}");
    let matrix = report();
    assert_eq!(
        matrix_row(&matrix, "limited", proof_row)["state"],
        "unknown"
    );
    assert_eq!(
        matrix_row(&matrix, "increment", proof_row)["state"],
        "unknown"
    );
}

#[test]
fn assurance_matrix_does_not_count_missing_samples_or_skipped_controls() {
    let dir = fresh_dir("matrix_observations");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    write_harvest(&dir, "harvest.json", "verified_value", 3);
    let output = claims(
        &dir,
        &source,
        &[
            "--observations",
            "harvest.json",
            "--controls",
            "--out-dir",
            "report",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let matrix = &json_report(&dir.join("report/claimbook.json"))["assurance_matrix"];
    let observed = matrix_row(matrix, "verified_value", "runtime_observation");
    assert_eq!(observed["state"], "observational");
    assert_eq!(observed["observation"]["supporting"], 1);
    let missing = matrix_row(matrix, "failing_value", "runtime_observation");
    assert_eq!(missing["state"], "unchecked");
    assert_eq!(missing["observation"]["status"], "not_observed");
    let skipped = matrix_row(matrix, "trusted_value", "negative_controls");
    assert_eq!(skipped["state"], "unchecked");
    assert_eq!(skipped["negative_controls"]["status"], "not_checked");
    assert_eq!(skipped["negative_controls"]["tested"], 0);
    assert_eq!(matrix["by_state"]["heuristic"], 0);
}

fn dual_checker_pin(path: &Path) -> String {
    mumei_core::native_bundle::sha256(&std::fs::read(path).expect("read bridge output"))
}

#[test]
fn dual_checker_release_compares_explicit_outcomes_bound_to_the_original_obligation() {
    use SecondCheckerOutcome::{Discharged, Nondecision, Refuted};

    for primary_refuted in [false, true] {
        let dir = fresh_dir("dual_checker_explicit");
        let source = copy_fixture(&dir, "dual_checker_release.mm", "dual_checker_release.mm");
        if primary_refuted {
            let text = std::fs::read_to_string(&source).unwrap();
            std::fs::write(&source, text.replace("body: { x + 1 }", "body: { x + 2 }")).unwrap();
        }
        let cert_path = certify(&dir, &source);
        let original: ProofCertificate = serde_json::from_value(json_report(&cert_path)).unwrap();
        let atom = &original.atoms[0];
        assert_eq!(
            atom.z3_check_result,
            if primary_refuted {
                status::Z3_SAT
            } else {
                status::Z3_UNSAT
            }
        );
        let bridge_path = dir.join("bridge.json");
        let cases: &[_] = if primary_refuted {
            &[(Some(Refuted), false, "agreement", "both_refuted")]
        } else {
            &[
                (None, false, "agreement", "both_discharged"),
                (Some(Discharged), false, "agreement", "both_discharged"),
                (Some(Refuted), false, "disagreement", "opposite_decisions"),
                (
                    Some(Nondecision),
                    false,
                    "incomparable",
                    "second_checker_nondecision",
                ),
                (
                    Some(Discharged),
                    true,
                    "incomparable",
                    "obligation_binding_mismatch",
                ),
                (
                    Some(Refuted),
                    true,
                    "incomparable",
                    "obligation_binding_mismatch",
                ),
                (
                    Some(Nondecision),
                    true,
                    "incomparable",
                    "obligation_binding_mismatch",
                ),
            ]
        };
        for &(outcome, different, comparison, reason) in cases {
            let mut checked_atom = atom.clone();
            if different {
                checked_atom.name.push_str("_different");
            }
            let binding = outcome.map(|_| ObligationBinding::for_atom(&checked_atom));
            let mut bridge = original.clone();
            bridge.atoms[0].lean_dual_check = Some(LeanResultMetadata {
                status: if outcome == Some(Refuted) {
                    "refuted"
                } else {
                    status::LEAN_STATUS_VERIFIED
                }
                .into(),
                theorem_name: "increment_correct".into(),
                translator_version: verification::LEAN_TRANSLATOR_VERSION.into(),
                bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.into(),
                axiom_audit: Some("passed".into()),
                kernel_axioms: Some(vec![]),
                known_witness_used: Some(false),
                outcome,
                obligation_binding: binding,
                refutation: (outcome == Some(Refuted)).then(|| SecondCheckerRefutation {
                    assignments: [("x".into(), "0".into())].into(),
                    violated_clause: Some("ensures".into()),
                    ..Default::default()
                }),
                ..Default::default()
            });
            std::fs::write(&bridge_path, serde_json::to_vec(&bridge).unwrap()).unwrap();
            let output = claims(
                &dir,
                &source,
                &[
                    "--require-dual-checker",
                    bridge_path.to_str().unwrap(),
                    &dual_checker_pin(&bridge_path),
                ],
            );
            let accepted = reason == "both_discharged";
            assert_eq!(
                output.status.code(),
                Some(i32::from(!accepted)),
                "{reason}: {output:?}"
            );
            let report = &json_report(&dir.join("claimbook.json"))["dual_checker_release"];
            let atom_report = &report["atoms"][0];
            let bound = outcome.is_some() && !different;
            assert_eq!(report["accepted"], accepted);
            assert_eq!(report["blockers"], json!([]));
            assert_eq!(report["agreement"], u32::from(comparison == "agreement"));
            assert_eq!(
                report["comparable"],
                u32::from(comparison != "incomparable")
            );
            assert_eq!(
                report["incomparable"],
                u32::from(comparison == "incomparable")
            );
            assert_eq!(atom_report["comparison"], comparison);
            assert_eq!(atom_report["reason"], reason);
            assert_eq!(atom_report["obligation_bound"], bound);
            if let Some(outcome) = outcome {
                let wire_outcome = match outcome {
                    Discharged => "discharged",
                    Refuted => "refuted",
                    Nondecision => "nondecision",
                };
                assert_eq!(atom_report["second_checker_outcome"], wire_outcome);
                let markdown = std::fs::read_to_string(dir.join("CLAIMBOOK.md")).unwrap();
                let binding_text = if bound { "yes" } else { "no" };
                assert!(markdown.contains(&format!(
                    "| `increment` | `{comparison}` | `{reason}` | `{wire_outcome}` | {binding_text} |"
                )));
            } else {
                assert!(atom_report.get("second_checker_outcome").is_none());
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[test]
fn dual_checker_release_rejects_unusable_evidence_and_is_opt_in() {
    let dir = fresh_dir("dual_checker_inputs");
    let source = copy_fixture(&dir, "dual_checker_release.mm", "dual_checker_release.mm");
    let original = certify(&dir, &source);
    let digest = dual_checker_pin(&original);
    assert!(claims(&dir, &source, &[]).status.success());
    assert!(json_report(&dir.join("claimbook.json"))
        .get("dual_checker_release")
        .is_none());

    const BRIDGE_SENTINEL: &str = "fake-dual-checker-bridge-sentinel";
    const PIN_SENTINEL: &str = "fake-dual-checker-pin-sentinel";
    let fake = dir.join(BRIDGE_SENTINEL);
    std::fs::write(&fake, BRIDGE_SENTINEL).unwrap();
    let invalid_digest = dual_checker_pin(&fake);
    let other_dir = fresh_dir("dual_checker_other_obligation");
    let other_source = copy_fixture(
        &other_dir,
        "dual_checker_release.mm",
        "dual_checker_release.mm",
    );
    let other_text = std::fs::read_to_string(&other_source)
        .unwrap()
        .replace("x + 1", "x + 2");
    std::fs::write(&other_source, other_text).unwrap();
    let other_cert = certify(&other_dir, &other_source);
    let other_digest = dual_checker_pin(&other_cert);
    let reports = dir.join("reports");
    for (bridge, pin, blocker, reason) in [
        (original.as_path(), digest.as_str(), None, "no_lean_proof"),
        (
            original.as_path(),
            PIN_SENTINEL,
            Some("bridge_digest_mismatch"),
            "unbound_evidence",
        ),
        (
            original.as_path(),
            &"0".repeat(64),
            Some("bridge_digest_mismatch"),
            "unbound_evidence",
        ),
        (
            fake.as_path(),
            invalid_digest.as_str(),
            Some("bridge_input_invalid"),
            "unbound_evidence",
        ),
        (
            other_cert.as_path(),
            other_digest.as_str(),
            Some("evidence_identity_mismatch"),
            "unbound_evidence",
        ),
        (
            Path::new("missing.json"),
            digest.as_str(),
            Some("bridge_input_unavailable"),
            "unbound_evidence",
        ),
    ] {
        let output = claims(
            &dir,
            &source,
            &[
                "--out-dir",
                reports.to_str().unwrap(),
                "--require-dual-checker",
                bridge.to_str().unwrap(),
                pin,
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        for sentinel in [BRIDGE_SENTINEL, PIN_SENTINEL] {
            assert!(!String::from_utf8_lossy(&output.stdout).contains(sentinel));
            assert!(!String::from_utf8_lossy(&output.stderr).contains(sentinel));
            for name in ["claimbook.json", "CLAIMBOOK.md"] {
                assert!(!std::fs::read_to_string(reports.join(name))
                    .unwrap()
                    .contains(sentinel));
            }
        }
        let report = &json_report(&reports.join("claimbook.json"))["dual_checker_release"];
        assert_eq!(report["accepted"], false);
        assert_eq!(report["agreement"], 0);
        assert_eq!(report["comparable"], 0);
        assert_eq!(report["incomparable"], 1);
        assert_eq!(report["atoms"][0]["reason"], reason);
        if let Some(blocker) = blocker {
            assert_eq!(report["blockers"], json!([blocker]));
        } else {
            assert_eq!(report["blockers"], json!([]));
        }
    }
    assert!(std::fs::read_to_string(reports.join("CLAIMBOOK.md"))
        .unwrap()
        .contains("| `checker` | `distinct_checkers` |"));
    std::fs::remove_dir_all(other_dir).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dual_checker_release_detects_changed_source_atom_set_and_missing_original() {
    let dir = fresh_dir("dual_checker_source");
    let source = copy_fixture(&dir, "dual_checker_release.mm", "dual_checker_release.mm");
    let original = certify(&dir, &source);
    let digest = dual_checker_pin(&original);
    let flags = [
        "--require-dual-checker",
        original.to_str().unwrap(),
        &digest,
    ];
    let initial = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, initial.replace("x + 1", "x + 2")).unwrap();
    assert_eq!(claims(&dir, &source, &flags).status.code(), Some(1));
    assert_eq!(
        json_report(&dir.join("claimbook.json"))["dual_checker_release"]["atoms"][0]["reason"],
        "stale_source"
    );
    std::fs::write(&source, initial.replace("increment", "other_atom")).unwrap();
    assert_eq!(claims(&dir, &source, &flags).status.code(), Some(1));
    assert_eq!(
        json_report(&dir.join("claimbook.json"))["dual_checker_release"]["blockers"],
        json!(["atom_set_mismatch"])
    );

    let bridge = dir.join("bridge.json");
    std::fs::rename(&original, &bridge).unwrap();
    let flags = ["--require-dual-checker", bridge.to_str().unwrap(), &digest];
    assert_eq!(claims(&dir, &source, &flags).status.code(), Some(1));
    assert_eq!(
        json_report(&dir.join("claimbook.json"))["dual_checker_release"]["blockers"],
        json!(["missing_original"])
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "requires a prepared Lean checkout specified by MUMEI_DUAL_CHECK_LEAN_REPO"]
#[cfg(unix)]
fn dual_checker_release_accepts_live_z3_and_lean() {
    let book = run_live_dual_checker("dual_checker_release.mm", false);
    let report = &book["dual_checker_release"];
    assert_eq!(report["accepted"], true);
    assert_eq!(report["agreement"], 1);
    assert_eq!(report["comparable"], 1);
    assert_eq!(report["incomparable"], 0);
    assert_eq!(report["stages"].as_array().unwrap().len(), 6);
    assert_eq!(book["claims"][0]["grade"], "G4");
}

#[test]
#[ignore = "requires a prepared Lean checkout specified by MUMEI_DUAL_CHECK_LEAN_REPO"]
#[cfg(unix)]
fn dual_checker_release_accepts_live_quantified_postconditions() {
    let book = run_live_dual_checker("dual_checker_quantified_release.mm", true);
    let report = &book["dual_checker_release"];
    assert_eq!(report["accepted"], true);
    assert_eq!(report["agreement"], 2);
    assert_eq!(report["comparable"], 2);
    assert_eq!(report["incomparable"], 0);
}

#[cfg(unix)]
fn run_live_dual_checker(fixture: &str, use_tactic_search: bool) -> Value {
    let lean_repo =
        PathBuf::from(std::env::var_os("MUMEI_DUAL_CHECK_LEAN_REPO").expect("set Lean checkout"));
    let dir = fresh_dir("dual_checker_live");
    let lean_dir = dir.join("lean");
    std::fs::create_dir(&lean_dir).unwrap();
    // Lean resolves source symlinks and rejects sources outside the Lake root.
    let copy_modules = Command::new("cp")
        .arg("-R")
        .arg(lean_repo.join("MumeiLean"))
        .arg(&lean_dir)
        .output()
        .unwrap();
    assert!(copy_modules.status.success(), "{copy_modules:?}");
    for entry in [
        "MumeiLean.lean",
        "lakefile.lean",
        "lake-manifest.json",
        "lean-toolchain",
    ] {
        std::fs::copy(lean_repo.join(entry), lean_dir.join(entry)).unwrap();
    }
    std::fs::create_dir(lean_dir.join(".lake")).unwrap();
    std::os::unix::fs::symlink(
        lean_repo.join(".lake/packages"),
        lean_dir.join(".lake/packages"),
    )
    .unwrap();
    let generated = lean_dir.join("generated");
    std::fs::create_dir(&generated).unwrap();
    std::fs::copy(
        lean_repo.join("generated/Generated.lean"),
        generated.join("Generated.lean"),
    )
    .unwrap();
    let source = copy_fixture(&dir, fixture, fixture);
    let original = certify(&dir, &source);
    let bridge = dir.join("bridge.json");
    let mut bridge_command = Command::new("python3");
    bridge_command
        .arg(lean_repo.join("scripts/bridge.py"))
        .arg("--dual-check");
    if !use_tactic_search {
        bridge_command.arg("--no-tactic-search");
    }
    let bridge_run = bridge_command
        .arg("--cert")
        .arg(&original)
        .arg("--repo-dir")
        .arg(&lean_dir)
        .arg("--out-dir")
        .arg(&generated)
        .arg("--lean-cert-out")
        .arg(&bridge)
        .current_dir(&lean_dir)
        .output()
        .unwrap();
    assert!(bridge_run.status.success(), "{bridge_run:?}");
    let output = claims(
        &dir,
        &source,
        &[
            "--require-dual-checker",
            bridge.to_str().unwrap(),
            &dual_checker_pin(&bridge).to_ascii_uppercase(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let book = json_report(&dir.join("claimbook.json"));
    std::fs::remove_dir_all(dir).unwrap();
    book
}

const EXTERNAL_CHECK_INPUTS: [(&str, &[u8]); 4] = [
    ("artifact", b"replay"),
    ("toolchain", b"toolchain with bridge inventory"),
    ("options", b"effective options"),
    ("profile", b"checking profile"),
];

const EXTERNAL_CHECK_ARGS: [&str; 8] = [
    "--out-dir",
    "report",
    "--external-check-claim",
    "claim.json",
    "artifact",
    "toolchain",
    "options",
    "profile",
];

fn external_check_claim(dir: &Path) -> Value {
    let mut key = serde_json::Map::new();
    for (name, bytes) in EXTERNAL_CHECK_INPUTS {
        std::fs::write(dir.join(name), bytes).expect("write external check input");
        key.insert(
            format!("{name}_sha256"),
            json!(mumei_core::native_bundle::sha256(bytes)),
        );
    }
    json!({
        "schema": "mumei.external-check-claim/v1",
        "check": "translator_acceptance",
        "freshness_key": key,
        "provenance": {"report_sha256": "a".repeat(64)},
        "reported_outcome": "failed"
    })
}

#[test]
fn external_check_claim_reports_freshness_without_upgrading_verdict() {
    let dir = fresh_dir("external_check");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let report = dir.join("report/claimbook.json");
    assert!(claims(&dir, &source, &EXTERNAL_CHECK_ARGS[..2])
        .status
        .success());
    let baseline = json_report(&report);
    let baseline_book: mumei_core::claimbook::ClaimBook =
        serde_json::from_value(baseline.clone()).expect("read legacy Claim Book");
    assert!(baseline_book.external_check.is_none());
    assert!(baseline.get("external_check").is_none());

    let claim = external_check_claim(&dir);
    let claim_bytes = serde_json::to_vec(&claim).unwrap();
    let claim_path = dir.join("claim.json");
    std::fs::write(&claim_path, &claim_bytes).unwrap();
    let run = || {
        let output = claims(&dir, &source, &EXTERNAL_CHECK_ARGS);
        assert!(output.status.success(), "{:?}", output);
        let mut value = json_report(&report);
        let projection = value
            .as_object_mut()
            .unwrap()
            .remove("external_check")
            .unwrap();
        let matrix = &mut value["assurance_matrix"];
        let expected_state = if projection["status"] == "stale" {
            "stale"
        } else {
            "identity_only"
        };
        assert_eq!(
            matrix_row(matrix, "module", "external_check")["state"],
            expected_state
        );
        matrix["rows"]
            .as_array_mut()
            .unwrap()
            .retain(|row| row["claim"] != "external_check");
        matrix["by_state"][expected_state] =
            baseline["assurance_matrix"]["by_state"][expected_state].clone();
        assert_eq!(value, baseline);
        let markdown = std::fs::read_to_string(dir.join("report/CLAIMBOOK.md")).unwrap();
        (
            projection,
            String::from_utf8(output.stdout).unwrap(),
            markdown,
        )
    };
    let (projection, stdout, markdown) = run();
    assert_eq!(
        projection,
        json!({
            "status": "freshness_only",
            "check": "translator_acceptance",
            "provenance": claim["provenance"],
            "reported_outcome": "failed"
        })
    );
    assert!(stdout.contains("freshness only (not re-run)"));
    assert!(markdown.contains("freshness only (not re-run). Reported outcome: `failed`"));

    for (dimension, bytes) in EXTERNAL_CHECK_INPUTS {
        let path = dir.join(dimension);
        std::fs::write(&path, b"new bytes").unwrap();
        let (projection, stdout, markdown) = run();
        assert_eq!(
            projection,
            json!({
                "status": "stale",
                "check": "translator_acceptance",
                "changed_dimensions": [dimension]
            })
        );
        assert!(stdout.contains("stale; claim excluded"));
        assert!(markdown.contains(&format!("stale; claim excluded (changed: {dimension})")));
        assert!(!markdown.contains("Reported outcome:"));
        std::fs::write(&path, bytes).unwrap();
    }
    for (dimension, _) in EXTERNAL_CHECK_INPUTS {
        std::fs::write(dir.join(dimension), b"changed bytes").unwrap();
    }
    let (projection, _, markdown) = run();
    assert_eq!(
        projection,
        json!({
            "status": "stale",
            "check": "translator_acceptance",
            "changed_dimensions": ["artifact", "toolchain", "options", "profile"]
        })
    );
    assert!(markdown.contains("changed: artifact, toolchain, options, profile"));
    for (dimension, bytes) in EXTERNAL_CHECK_INPUTS {
        std::fs::write(dir.join(dimension), bytes).unwrap();
    }
    assert_eq!(std::fs::read(&claim_path).unwrap(), claim_bytes);
    assert_eq!(run().0["reported_outcome"], "failed");

    let mut replacement = claim;
    replacement["provenance"]["report_sha256"] = json!("b".repeat(64));
    for outcome in ["inconclusive", "passed"] {
        replacement["reported_outcome"] = json!(outcome);
        std::fs::write(&claim_path, serde_json::to_vec(&replacement).unwrap()).unwrap();
        let (projection, _, markdown) = run();
        assert_eq!(projection["status"], "freshness_only");
        assert_eq!(projection["reported_outcome"], outcome);
        assert_eq!(projection["provenance"], replacement["provenance"]);
        assert!(markdown.contains(&format!("Reported outcome: `{outcome}`")));
    }
    let mut gate_args = EXTERNAL_CHECK_ARGS.to_vec();
    gate_args.extend(["--require-grade", "G4"]);
    assert_eq!(claims(&dir, &source, &gate_args).status.code(), Some(1));
}

#[test]
fn external_check_claim_rejects_missing_malformed_or_ambiguous_inputs() {
    let dir = fresh_dir("invalid_external_check");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let valid = external_check_claim(&dir);
    let claim_path = dir.join("claim.json");
    let reject = |message: &str| {
        let output = claims(&dir, &source, &EXTERNAL_CHECK_ARGS);
        assert_eq!(output.status.code(), Some(4), "{:?}", output);
        assert!(String::from_utf8(output.stderr).unwrap().contains(message));
        assert!(!dir.join("report").exists());
    };
    reject("cannot read claim");

    let mut invalid = Vec::new();
    for name in [
        "schema",
        "check",
        "freshness_key",
        "provenance",
        "reported_outcome",
    ] {
        let mut value = valid.clone();
        value.as_object_mut().unwrap().remove(name);
        invalid.push(value);
    }
    for (field, value) in [
        ("schema", json!("mumei.external-check-claim/v2")),
        ("check", json!("unknown_check")),
        ("reported_outcome", json!("verified")),
        ("additional", json!(true)),
        ("provenance", json!(["a".repeat(64)])),
    ] {
        let mut claim = valid.clone();
        claim[field] = value;
        invalid.push(claim);
    }
    for (name, _) in EXTERNAL_CHECK_INPUTS {
        let mut value = valid.clone();
        let key = format!("{name}_sha256");
        value["freshness_key"][&key] = json!("A".repeat(64));
        invalid.push(value);
        let mut value = valid.clone();
        value["freshness_key"].as_object_mut().unwrap().remove(&key);
        invalid.push(value);
    }
    let mut invalid_report = valid.clone();
    invalid_report["provenance"]["report_sha256"] = json!("g".repeat(64));
    invalid.push(invalid_report);

    for value in invalid {
        std::fs::write(&claim_path, serde_json::to_vec(&value).unwrap()).unwrap();
        reject("invalid external check claim");
    }
    let duplicate = valid.to_string().replacen(
        "\"reported_outcome\":",
        "\"reported_outcome\":\"passed\",\"reported_outcome\":",
        1,
    );
    std::fs::write(&claim_path, duplicate).unwrap();
    reject("invalid external check claim");
    let duplicate_digest = valid.to_string().replacen(
        "\"report_sha256\":",
        &format!(
            "\"report_sha256\":\"{}\",\"report_sha256\":",
            "d".repeat(64)
        ),
        1,
    );
    std::fs::write(&claim_path, duplicate_digest).unwrap();
    reject("invalid external check claim");

    std::fs::write(&claim_path, serde_json::to_vec(&valid).unwrap()).unwrap();
    for (dimension, bytes) in EXTERNAL_CHECK_INPUTS {
        let input = dir.join(dimension);
        std::fs::remove_file(&input).unwrap();
        reject(&format!("cannot read {dimension}"));
        std::fs::write(input, bytes).unwrap();
    }
    for (name, len) in [
        ("claim.json", 64 * 1024 + 1),
        ("artifact", 32 * 1024 * 1024 + 1),
    ] {
        let path = dir.join(name);
        let original = std::fs::read(&path).unwrap();
        std::fs::File::create(&path).unwrap().set_len(len).unwrap();
        reject("unsupported component type or size");
        std::fs::write(path, original).unwrap();
    }
    let too_few = claims(&dir, &source, &EXTERNAL_CHECK_ARGS[..7]);
    assert_eq!(too_few.status.code(), Some(2), "{:?}", too_few);
    let mut repeated = EXTERNAL_CHECK_ARGS.to_vec();
    repeated.extend_from_slice(&EXTERNAL_CHECK_ARGS[2..]);
    let repeated = claims(&dir, &source, &repeated);
    assert_eq!(repeated.status.code(), Some(2), "{:?}", repeated);
    assert!(!dir.join("report").exists());

    let output_path = dir.join("CLAIMBOOK.md");
    std::fs::write(&output_path, b"must not be overwritten").unwrap();
    let mut args = EXTERNAL_CHECK_ARGS;
    args[1] = ".";
    args[7] = "CLAIMBOOK.md";
    let output = claims(&dir, &source, &args);
    assert_eq!(output.status.code(), Some(4), "{:?}", output);
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("must not refer to the CLAIMBOOK.md output"));
    assert_eq!(
        std::fs::read(&output_path).unwrap(),
        b"must not be overwritten"
    );
}

#[test]
fn external_check_claim_does_not_echo_raw_inputs_or_invalid_values() {
    const SENTINEL: &str = "obviously-fake-external-check-secret";
    let dir = fresh_dir("external_check_output");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let mut claim = external_check_claim(&dir);
    std::fs::write(dir.join("options"), SENTINEL).unwrap();
    claim["freshness_key"]["options_sha256"] =
        json!(mumei_core::native_bundle::sha256(SENTINEL.as_bytes()));
    let claim_path = dir.join("claim.json");
    std::fs::write(&claim_path, serde_json::to_vec(&claim).unwrap()).unwrap();
    let output = claims(&dir, &source, &EXTERNAL_CHECK_ARGS);
    assert!(output.status.success(), "{:?}", output);
    assert_eq!(
        json_report(&dir.join("report/claimbook.json"))["external_check"]["status"],
        "freshness_only"
    );
    for bytes in [
        output.stdout,
        output.stderr,
        std::fs::read(dir.join("report/claimbook.json")).unwrap(),
        std::fs::read(dir.join("report/CLAIMBOOK.md")).unwrap(),
    ] {
        assert!(!String::from_utf8_lossy(&bytes).contains(SENTINEL));
    }
    claim["provenance"]["report_sha256"] = json!(SENTINEL);
    std::fs::write(&claim_path, serde_json::to_vec(&claim).unwrap()).unwrap();
    let output = claims(&dir, &source, &EXTERNAL_CHECK_ARGS);
    assert_eq!(output.status.code(), Some(4));
    assert!(!String::from_utf8_lossy(&output.stdout).contains(SENTINEL));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("invalid external check claim"));
    assert!(!error.contains(SENTINEL));
}

fn files_under(root: &Path) -> BTreeSet<PathBuf> {
    fn collect(root: &Path, current: &Path, files: &mut BTreeSet<PathBuf>) {
        for entry in std::fs::read_dir(current).expect("read directory") {
            let path = entry.expect("read directory entry").path();
            if path.is_dir() {
                collect(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root)
                        .expect("path under root")
                        .to_path_buf(),
                );
            }
        }
    }

    let mut files = BTreeSet::new();
    collect(root, root, &mut files);
    files
}

fn atom<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["claims"]
        .as_array()
        .expect("claims array")
        .iter()
        .find(|claim| claim["atom"] == name)
        .unwrap_or_else(|| panic!("claim {name:?} missing from {report}"))
}

fn without_discrimination(mut report: Value) -> Value {
    for claim in report["claims"].as_array_mut().expect("claims array") {
        claim
            .as_object_mut()
            .expect("claim object")
            .remove("discrimination");
    }
    report["summary"]
        .as_object_mut()
        .expect("summary object")
        .remove("by_discrimination");
    let matrix = &mut report["assurance_matrix"];
    matrix["rows"]
        .as_array_mut()
        .expect("assurance matrix rows")
        .retain(|row| row["claim"] != "negative_controls");
    matrix["by_state"]["heuristic"] = json!(0);
    report
}

fn write_source(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("write source fixture");
    path
}

#[test]
fn trust_inventory_groups_imported_boundaries_and_transitive_callers() {
    let dir = tempfile::tempdir().expect("test directory");
    write_source(
        dir.path(),
        "boundary.mm",
        r#"
trusted atom leaf(x: i64) -> i64
  requires assume: x > 0;
  ensures: result == x;
  body: { x }

extern "C" {
  fn native_call(x: i64) -> i64
    requires: true;
    ensures: result == x;
}
"#,
    );
    write_source(
        dir.path(),
        "main.mm",
        r#"
import "boundary" as dep;

atom middle(x: i64) -> i64
  requires: x > 0;
  ensures: true;
  body: { dep::native_call(dep::leaf(x)) }

atom boundary_top(x: i64) -> i64
  requires: true;
  ensures: true;
  body: { middle(x) }
"#,
    );
    let output = claims(
        dir.path(),
        Path::new("main.mm"),
        &["--trust-inventory", "--out-dir", "reports"],
    );
    assert!(output.status.success(), "{output:?}");
    let report_dir = dir.path().join("reports");
    let inventory = json_report(&report_dir.join("trust-inventory.json"));
    let book = json_report(&report_dir.join("claimbook.json"));
    assert_eq!(book["trust_inventory"], inventory);
    assert_eq!(inventory["schema"], "mumei.trust-inventory/v1");
    for kind in ["trusted_atom", "assumed_clause", "extern_ffi"] {
        assert_eq!(inventory["by_module"]["boundary.mm"][kind], 1);
        assert_eq!(inventory["by_module"]["main.mm"][kind], 0);
    }
    assert_eq!(inventory["by_kind"]["assume"], 0);
    assert_eq!(inventory["by_kind"]["skip"], 0);
    assert_eq!(inventory["by_kind"]["trusted_atom"], 1);
    assert_eq!(inventory["by_kind"]["extern_ffi"], 1);
    assert_eq!(inventory["extern_axiom_count"], 4);
    assert_eq!(
        inventory["extern_axioms"],
        json!([{
            "module": "boundary.mm",
            "atom": "native_call",
            "abi": "C",
            "backing_symbol": "native_call",
            "backing_symbol_origin": "extern_declaration",
            "backing_symbol_status": "unverified",
            "requires": "true",
            "requires_status": "unverified",
            "ensures": "result == x",
            "ensures_status": "unverified",
            "runtime_premise": "foreign implementation conforms to C ABI and language runtime invariants",
            "runtime_premise_status": "unverified",
            "satisfaction_witness": "unverified",
            "concurrency_soundness": "unverified",
            "axiom_count": 4,
            "dependent_atoms": [
                {"module": "main.mm", "atom": "boundary_top"},
                {"module": "main.mm", "atom": "middle"}
            ]
        }])
    );
    assert_eq!(
        inventory["non_trust_skips"],
        json!([
            {"module": "boundary.mm", "atom": "leaf", "reason": "import"}
        ])
    );
    for entry in inventory["entries"].as_array().expect("inventory entries") {
        assert_eq!(
            entry["dependent_atoms"],
            json!([
                {"module": "main.mm", "atom": "boundary_top"},
                {"module": "main.mm", "atom": "middle"}
            ])
        );
    }
    let markdown = std::fs::read_to_string(report_dir.join("CLAIMBOOK.md")).unwrap();
    assert!(markdown.contains("## Trust Inventory"));
    assert!(markdown.contains(
        "| boundary.mm | extern_ffi | native_call | C | main.mm: boundary_top, main.mm: middle |"
    ));
    assert!(markdown.contains("### Extern Axiom Inventory"));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("Trust Inventory"));
    assert!(stdout.contains("| boundary.mm | 1 | 0 | 1 | 1 | 0 | 0 | 1 |"));
    assert!(stdout.contains("Extern axioms: 4"));
}

#[test]
fn extern_axioms_remain_unverified_with_a_certified_wrapper_and_a_legacy_baseline() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_source(
        dir.path(),
        "main.mm",
        r#"
extern "C" {
    fn native() -> i64;
}
atom wrapper() -> i64
  ensures: result == 1;
  body: { let ignored = native(); 1 }
"#,
    );
    let cert = json_report(&certify(dir.path(), &source));
    assert!(cert["atoms"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| { entry["name"] == "wrapper" && entry["status"] == status::VERIFIED }));

    let mut baseline = empty_trust_baseline();
    baseline["entries"] = json!([{
        "module": "main.mm", "atom": "native", "kind": "extern_ffi", "detail": "C",
        "dependent_atoms": []
    }]);
    std::fs::write(
        dir.path().join("baseline.json"),
        serde_json::to_vec(&baseline).unwrap(),
    )
    .unwrap();
    let output = claims(
        dir.path(),
        Path::new("main.mm"),
        &["--trust-baseline", "baseline.json"],
    );
    assert!(output.status.success(), "{output:?}");
    let book = json_report(&dir.path().join("claimbook.json"));
    assert_eq!(
        book["trust_gate"],
        json!({"schema": "mumei.trust-gate/v1", "accepted": true,
               "added": [], "unchanged": 1, "removed": 0})
    );
    let inventory = &book["trust_inventory"];
    assert_eq!(inventory["by_kind"]["trusted_atom"], 0);
    assert_eq!(inventory["by_kind"]["extern_ffi"], 1);
    assert_eq!(inventory["extern_axiom_count"], 2);
    let axioms = &inventory["extern_axioms"][0];
    for clause in ["requires", "ensures"] {
        assert_eq!(axioms.get(clause), Some(&Value::Null));
        assert_eq!(axioms[format!("{clause}_status")], "missing");
    }
    for field in [
        "backing_symbol_status",
        "runtime_premise_status",
        "satisfaction_witness",
        "concurrency_soundness",
    ] {
        assert_eq!(axioms[field], "unverified");
    }
    assert_eq!(
        axioms["dependent_atoms"],
        json!([{"module": "main.mm", "atom": "wrapper"}])
    );
}

#[test]
fn trust_inventory_loads_adjacent_evidence_for_the_resolved_module() {
    let dir = tempfile::tempdir().unwrap();
    let imported = write_source(
        dir.path(),
        "dep.mm",
        "trusted atom boundary() -> i64 body: { 0 }",
    );
    write_source(dir.path(), "main.mm", "import \"dep\" as d;\n");
    let sidecar = certify(dir.path(), &imported);
    let mut certificate = json_report(&sidecar);
    certificate["atoms"][0]["status"] = json!("skipped");
    std::fs::write(&sidecar, serde_json::to_vec(&certificate).unwrap()).unwrap();

    let run = || claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    let output = run();
    assert!(output.status.success(), "{output:?}");
    let inventory = json_report(&dir.path().join("trust-inventory.json"));
    assert_eq!(inventory["by_module"]["dep.mm"]["skip"], 1);
    // A skipped certificate is skip evidence, not successful import reuse:
    // source-adjacent `.proof.json` certificates do not mark the atom proven.
    assert_eq!(inventory["non_trust_skips"], json!([]));

    certificate["file"] = json!("../FAKE_PRIVATE_PATH/dep.mm");
    std::fs::write(&sidecar, serde_json::to_vec(&certificate).unwrap()).unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(4));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("certificate identifies a different module"));
    assert!(!stderr.contains("FAKE_PRIVATE_PATH"));
}

#[test]
fn trust_inventory_accepts_an_imported_certificate_with_a_dot_relative_source() {
    let dir = tempfile::tempdir().unwrap();
    write_source(
        dir.path(),
        "dep.mm",
        "trusted atom boundary() -> i64 body: { 0 }",
    );
    write_source(dir.path(), "main.mm", "import \"dep\" as d;\n");
    let verify = run_in(dir.path(), &["verify", "./dep.mm", "--proof-cert"]);
    assert!(verify.status.success(), "{verify:?}");
    let sidecar = json_report(&dir.path().join("dep.proof.json"));
    assert_eq!(sidecar["file"], "./dep.mm");

    let output = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    assert!(output.status.success(), "{output:?}");
    let inventory = json_report(&dir.path().join("trust-inventory.json"));
    assert_eq!(inventory["by_module"]["dep.mm"]["trusted_atom"], 1);
}

#[test]
fn trust_inventory_rejects_oversized_and_invalid_imported_sidecars() {
    let dir = tempfile::tempdir().unwrap();
    write_source(dir.path(), "dep.mm", "atom boundary() -> i64 body: { 0 }");
    write_source(dir.path(), "main.mm", "import \"dep\";\n");
    let sidecar = dir.path().join("dep.proof.json");
    std::fs::File::create(&sidecar)
        .unwrap()
        .set_len(32 * 1024 * 1024 + 1)
        .unwrap();
    let run = || claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    let output = run();
    assert_eq!(output.status.code(), Some(4));
    assert!(String::from_utf8(output.stderr)
        .unwrap()
        .contains("unsupported component type or size"));
    assert!(claims(dir.path(), Path::new("main.mm"), &[])
        .status
        .success());

    std::fs::write(&sidecar, b"\"FAKE_PRIVATE_CERTIFICATE_CONTENT\"").unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(4));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("invalid certificate JSON"));
    assert!(!stderr.contains("FAKE_PRIVATE_CERTIFICATE_CONTENT"));

    #[cfg(unix)]
    {
        std::fs::remove_file(&sidecar).unwrap();
        std::os::unix::fs::symlink(dir.path().join("missing"), &sidecar).unwrap();
        let output = run();
        assert_eq!(output.status.code(), Some(4));
        assert!(String::from_utf8(output.stderr)
            .unwrap()
            .contains("unsupported component type or size"));
    }
}

#[test]
fn trust_inventory_separates_clause_skips_from_warm_cache_and_lean_evidence() {
    let dir = tempfile::tempdir().expect("test directory");
    let source = write_source(
        dir.path(),
        "main.mm",
        r#"
atom complete(x: i64) -> i64
  requires: true;
  ensures: result == x;
  body: { x }

atom partial(x: i64) -> i64
  requires: is_hex_digit(x);
  ensures: result == x;
  body: { x }
"#,
    );
    let verify = || run_in(dir.path(), &["verify", "--json", "--proof-cert", "main.mm"]);
    assert_eq!(verify().status.code(), Some(3));
    let output = verify();
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let skip_reason = &report["skipped_clause_details"][0]["message"];
    assert!(skip_reason
        .as_str()
        .unwrap()
        .contains("requires clause 'is_hex_digit(x)'"));
    let path = source.with_extension("proof.json");
    let mut cert: ProofCertificate = serde_json::from_value(json_report(&path)).unwrap();
    assert_eq!(
        cert.atoms
            .iter()
            .find(|atom| atom.name == "partial")
            .unwrap()
            .status,
        status::UNVERIFIABLE
    );
    let complete = cert
        .atoms
        .iter_mut()
        .find(|atom| atom.name == "complete")
        .unwrap();
    complete.lean_dual_check = Some(LeanResultMetadata {
        translator_version: verification::LEAN_TRANSLATOR_VERSION.to_owned(),
        bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_owned(),
        kernel_axioms: Some(vec!["propext".to_owned()]),
        ..LeanResultMetadata::default()
    });
    refresh_certificate_integrity(&mut cert);
    std::fs::write(&path, serde_json::to_vec(&cert).unwrap()).unwrap();

    let output = claims(
        dir.path(),
        Path::new("main.mm"),
        &["--trust-inventory", "--format", "json"],
    );
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path().join("CLAIMBOOK.md").exists());
    let inventory = json_report(&dir.path().join("trust-inventory.json"));
    assert_eq!(inventory["by_kind"]["skip"], 1);
    assert_eq!(inventory["by_kind"]["lean_axiom"], 1);
    assert_eq!(
        inventory["entries"],
        json!([
            {"module": "main.mm", "atom": "complete", "kind": "lean_axiom", "detail": "propext", "dependent_atoms": []},
            {"module": "main.mm", "atom": "partial", "kind": "skip", "detail": skip_reason, "dependent_atoms": []}
        ])
    );
    assert_eq!(
        inventory["non_trust_skips"],
        json!([
            {"module": "main.mm", "atom": "complete", "reason": "project_cache"}
        ])
    );
}

#[test]
fn trust_inventory_does_not_keep_deleted_assumptions_from_a_stale_certificate() {
    let dir = tempfile::tempdir().unwrap();
    let body = "atom boundary(x: i64) -> i64\n  requires assume: x > 0;\n  body: { x }";
    let source = write_source(dir.path(), "main.mm", body);
    certify(dir.path(), &source);
    let run = || {
        let output = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
        assert!(output.status.success(), "{output:?}");
        json_report(&dir.path().join("trust-inventory.json"))
    };
    assert_eq!(run()["by_kind"]["assumed_clause"], 1);
    std::fs::write(source, body.replace("requires assume:", "requires:")).unwrap();
    assert_eq!(run()["by_kind"]["assumed_clause"], 0);
}

#[test]
fn trust_inventory_links_generic_instances_and_their_callers_to_the_declaration() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_source(
        dir.path(),
        "main.mm",
        r#"
atom generic_boundary<T>(x: T) -> T
  requires: is_hex_digit(49);
  ensures: result == x;
  body: { x }
atom use_int() -> i64 body: { generic_boundary<i64>(49) }
atom use_bool() -> bool body: { generic_boundary<bool>(true) }
atom outer() -> i64 body: { use_int() }
"#,
    );
    let proof = json_report(&certify(dir.path(), &source));
    for name in ["generic_boundary<i64>", "generic_boundary<bool>"] {
        assert!(proof["atoms"]
            .as_array()
            .unwrap()
            .iter()
            .any(|atom| { atom["name"] == name && atom["status"] == "unverifiable" }));
    }
    let output = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    assert!(output.status.success(), "{output:?}");
    let inventory = json_report(&dir.path().join("trust-inventory.json"));
    assert_eq!(inventory["by_kind"]["skip"], 1);
    assert_eq!(inventory["entries"][0]["atom"], "generic_boundary");
    assert_eq!(
        inventory["entries"][0]["dependent_atoms"],
        json!([
            {"module": "main.mm", "atom": "outer"},
            {"module": "main.mm", "atom": "use_bool"},
            {"module": "main.mm", "atom": "use_int"}
        ])
    );
}

#[test]
fn trust_inventory_tracks_callbacks_passed_as_arguments() {
    let dir = tempfile::tempdir().unwrap();
    write_source(
        dir.path(),
        "main.mm",
        r#"
trusted atom leaf(x: i64) -> i64 body: { x }
atom apply(f: atom_ref(i64) -> i64) -> i64 body: { call(f, 42) }
atom uses_callback() -> i64 body: { apply(atom_ref(leaf)) }
atom outer() -> i64 body: { uses_callback() }
"#,
    );
    let output = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    assert!(output.status.success(), "{output:?}");
    let inventory = json_report(&dir.path().join("trust-inventory.json"));
    assert_eq!(
        inventory["entries"][0]["dependent_atoms"],
        json!([
            {"module": "main.mm", "atom": "outer"},
            {"module": "main.mm", "atom": "uses_callback"}
        ])
    );
}

#[test]
fn trust_inventory_counts_only_unverified_atoms_whose_body_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_source(
        dir.path(),
        "main.mm",
        r#"
unverified atom unchecked(x: i64) -> i64 body: { x }
unverified atom contracted(x: i64) -> i64 ensures: result == x; body: { x }
unverified atom covered(x: i64) -> i64 cover "reachable": x == 0; body: { x }
"#,
    );
    let proof = json_report(&certify(dir.path(), &source));
    assert_eq!(proof["atoms"].as_array().unwrap().len(), 3);
    for atom in proof["atoms"].as_array().unwrap() {
        assert_eq!(atom["status"], "verified", "{atom}");
    }
    for _ in 0..2 {
        let output = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
        assert!(output.status.success(), "{output:?}");
        let inventory = json_report(&dir.path().join("trust-inventory.json"));
        assert_eq!(
            inventory["entries"],
            json!([
                {"module": "main.mm", "atom": "unchecked", "kind": "skip",
                 "detail": "unverified atom with no contract to verify", "dependent_atoms": []}
            ])
        );
        std::fs::remove_file(source.with_extension("proof.json")).ok();
    }
}

#[test]
fn trust_inventory_reports_a_clean_module_and_respects_format_and_input_errors() {
    let dir = tempfile::tempdir().expect("test directory");
    write_source(dir.path(), "main.mm", "atom clean() -> i64 body: { 0 }");
    let input = Path::new("main.mm");
    let output = claims(dir.path(), input, &["--trust-inventory", "--format", "md"]);
    assert!(output.status.success(), "{output:?}");
    assert!(!dir.path().join("trust-inventory.json").exists());
    assert!(!dir.path().join("claimbook.json").exists());
    let markdown = std::fs::read_to_string(dir.path().join("CLAIMBOOK.md")).unwrap();
    assert!(markdown.contains("| main.mm | 0 | 0 | 0 | 0 | 0 | 0 | 0 |"));
    assert!(!markdown.contains("### Extern Axiom Inventory"));
    let broken = claims(
        dir.path(),
        Path::new("missing.mm"),
        &["--trust-inventory", "--out-dir", "error"],
    );
    assert_eq!(broken.status.code(), Some(4));
    assert!(String::from_utf8(broken.stderr)
        .unwrap()
        .contains("missing.mm"));
    assert!(!dir.path().join("error").exists());
}

#[test]
fn trust_gate_accepts_unchanged_or_decreased_trust_and_ignores_reuse() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_source(
        dir.path(),
        "main.mm",
        "trusted atom boundary(x: i64) -> i64 ensures: result == x; body: { x }",
    );
    certify(dir.path(), &source);
    certify(dir.path(), &source);
    let collect = claims(dir.path(), Path::new("main.mm"), &["--trust-inventory"]);
    assert!(collect.status.success(), "{collect:?}");
    let mut baseline = json_report(&dir.path().join("trust-inventory.json"));
    assert!(!baseline["non_trust_skips"].as_array().unwrap().is_empty());
    baseline["non_trust_skips"] = json!([]);
    baseline["entries"][0]["dependent_atoms"] =
        json!([{"module": "other.mm", "atom": "old_caller"}]);
    let duplicate = baseline["entries"][0].clone();
    baseline["entries"].as_array_mut().unwrap().push(duplicate);
    let baseline_path = dir.path().join("baseline.json");
    std::fs::write(&baseline_path, serde_json::to_vec(&baseline).unwrap()).unwrap();
    let check = || {
        let output = claims(
            dir.path(),
            Path::new("main.mm"),
            &["--trust-baseline", "baseline.json"],
        );
        assert!(output.status.success(), "{output:?}");
        json_report(&dir.path().join("claimbook.json"))["trust_gate"].clone()
    };
    assert_eq!(
        check(),
        json!({"schema": "mumei.trust-gate/v1", "accepted": true,
               "added": [], "unchanged": 1, "removed": 0})
    );
    std::fs::remove_file(source.with_extension("proof.json")).unwrap();
    std::fs::write(
        source,
        "atom boundary(x: i64) -> i64 ensures: result == x; body: { x }",
    )
    .unwrap();
    assert_eq!(
        check(),
        json!({"schema": "mumei.trust-gate/v1", "accepted": true,
               "added": [], "unchanged": 0, "removed": 1})
    );
}

fn empty_trust_baseline() -> Value {
    json!({
        "schema": "mumei.trust-inventory/v1",
        "by_kind": {},
        "by_module": {},
        "entries": [],
        "non_trust_skips": []
    })
}

fn trust_approval() -> Value {
    json!({
        "schema": "mumei.trust-approvals/v1",
        "approvals": [{
            "module": "main.mm",
            "kind": "assumed_clause",
            "atom": "boundary",
            "detail": "requires: x > 0",
            "reason": "FAKE_PRIVATE_REASON",
            "approver": "FAKE_PRIVATE_APPROVER",
            "revisit_trigger": "FAKE_PRIVATE_TRIGGER"
        }]
    })
}

#[test]
fn trust_gate_requires_an_exact_valid_approval_without_changing_claims() {
    let dir = tempfile::tempdir().unwrap();
    let source = write_source(
        dir.path(),
        "main.mm",
        "atom boundary(x: i64) -> i64 requires assume: x > 0; body: { x }",
    );
    certify(dir.path(), &source);
    std::fs::write(
        dir.path().join("baseline.json"),
        serde_json::to_vec(&empty_trust_baseline()).unwrap(),
    )
    .unwrap();
    let input = Path::new("main.mm");
    let ungated = claims(dir.path(), input, &[]);
    assert!(ungated.status.success(), "{ungated:?}");
    let book_path = dir.path().join("claimbook.json");
    let original = json_report(&book_path);
    assert!(original.get("trust_gate").is_none());

    let rejected = claims(dir.path(), input, &["--trust-baseline", "baseline.json"]);
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stdout).contains("Trust Gate: rejected"));
    assert_eq!(
        json_report(&book_path)["trust_gate"]["added"][0]["approved"],
        false
    );

    let approvals_path = dir.path().join("approvals.json");
    let check = |approval: &Value| {
        std::fs::write(&approvals_path, serde_json::to_vec(approval).unwrap()).unwrap();
        claims(
            dir.path(),
            input,
            &[
                "--trust-baseline",
                "baseline.json",
                "--trust-approvals",
                "approvals.json",
            ],
        )
    };
    let accepted = check(&trust_approval());
    assert!(accepted.status.success(), "{accepted:?}");
    let approved = json_report(&book_path);
    assert_eq!(approved["trust_gate"]["added"][0]["approved"], true);
    for key in ["claims", "certificate_integrity", "trusted_base"] {
        assert_eq!(approved[key], original[key]);
    }
    for key in ["by_effective_grade", "by_freshness", "total"] {
        assert_eq!(approved["summary"][key], original["summary"][key]);
    }
    let markdown = std::fs::read_to_string(dir.path().join("CLAIMBOOK.md")).unwrap();
    assert!(markdown.contains("## Trust Gate"));
    assert!(
        markdown.contains(r"| main.mm | assumed_clause | boundary | requires: x \> 0 | approved |")
    );
    for output in [
        String::from_utf8_lossy(&accepted.stdout),
        String::from_utf8_lossy(&accepted.stderr),
        approved.to_string().into(),
        markdown.into(),
    ] {
        assert!(!output.contains("FAKE_PRIVATE_"));
    }

    for (field, value) in [
        ("kind", "skip"),
        ("module", "other.mm"),
        ("atom", "other_atom"),
        ("detail", "requires: x > 1"),
    ] {
        let mut approval = trust_approval();
        approval["approvals"][0][field] = json!(value);
        assert_eq!(check(&approval).status.code(), Some(1), "{field}");
    }
    for field in ["reason", "approver", "revisit_trigger"] {
        let mut approval = trust_approval();
        approval["approvals"][0][field] = json!(" \t\n ");
        assert_eq!(check(&approval).status.code(), Some(1), "{field}");
        approval["approvals"][0][field] = json!("\u{85}\u{202f}");
        assert_eq!(check(&approval).status.code(), Some(1), "{field}");
        approval["approvals"][0]
            .as_object_mut()
            .unwrap()
            .remove(field);
        assert_eq!(check(&approval).status.code(), Some(1), "{field}");
    }
    let approvals_only = claims(dir.path(), input, &["--trust-approvals", "approvals.json"]);
    assert!(!approvals_only.status.success());
}

#[test]
fn trust_gate_rejects_unreadable_or_malformed_inputs_without_echoing_them() {
    let dir = tempfile::tempdir().unwrap();
    write_source(dir.path(), "main.mm", "atom clean() -> i64 body: { 0 }");
    let baseline = serde_json::to_vec(&empty_trust_baseline()).unwrap();
    let approvals = serde_json::to_vec(&trust_approval()).unwrap();
    let baseline_path = dir.path().join("baseline.json");
    let approvals_path = dir.path().join("approvals.json");
    let check = || {
        let output = claims(
            dir.path(),
            Path::new("main.mm"),
            &[
                "--trust-baseline",
                "baseline.json",
                "--trust-approvals",
                "approvals.json",
            ],
        );
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(!String::from_utf8_lossy(&output.stdout).contains("FAKE_PRIVATE"));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("Trust Gate: rejected"));
        assert!(!stderr.contains("FAKE_PRIVATE"));
    };
    for candidate in [&baseline_path, &approvals_path] {
        std::fs::write(&baseline_path, &baseline).unwrap();
        std::fs::write(&approvals_path, &approvals).unwrap();
        std::fs::write(candidate, b"\"FAKE_PRIVATE_FILE_CONTENTS\"").unwrap();
        check();
        std::fs::File::create(candidate)
            .unwrap()
            .set_len(32 * 1024 * 1024 + 1)
            .unwrap();
        check();
        std::fs::remove_file(candidate).unwrap();
        check();
        #[cfg(unix)]
        {
            let valid = if candidate == &baseline_path {
                &baseline
            } else {
                &approvals
            };
            let target = dir.path().join("target.json");
            std::fs::write(&target, valid).unwrap();
            std::os::unix::fs::symlink(target, candidate).unwrap();
            check();
            std::fs::remove_file(candidate).unwrap();
        }
    }
}

#[test]
fn trust_gate_treats_leading_dot_as_the_same_module_in_baselines_and_approvals() {
    let dir = tempfile::tempdir().unwrap();
    write_source(
        dir.path(),
        "main.mm",
        "atom boundary(x: i64) -> i64 requires assume: x > 0; body: { x }",
    );
    let check = |input, flags: &[&str]| claims(dir.path(), Path::new(input), flags);
    let inventory = check("././main.mm", &["--trust-inventory"]);
    assert!(inventory.status.success(), "{inventory:?}");
    let root = dir.path();
    std::fs::rename(
        root.join("trust-inventory.json"),
        root.join("baseline.json"),
    )
    .unwrap();
    let same = check("main.mm", &["--trust-baseline", "baseline.json"]);
    assert!(same.status.success(), "{same:?}");
    assert_eq!(
        json_report(&root.join("claimbook.json"))["trust_gate"]["unchanged"],
        1
    );

    std::fs::write(
        root.join("baseline.json"),
        serde_json::to_vec(&empty_trust_baseline()).unwrap(),
    )
    .unwrap();
    for (module, input) in [("main.mm", "./main.mm"), ("./main.mm", "main.mm")] {
        let mut approval = trust_approval();
        approval["approvals"][0]["module"] = json!(module);
        std::fs::write(
            root.join("approvals.json"),
            serde_json::to_vec(&approval).unwrap(),
        )
        .unwrap();
        let same = check(
            input,
            &[
                "--trust-baseline",
                "baseline.json",
                "--trust-approvals",
                "approvals.json",
            ],
        );
        assert!(same.status.success(), "{same:?}");
        assert_eq!(
            json_report(&root.join("claimbook.json"))["trust_gate"]["added"][0]["approved"],
            true
        );
    }
}

#[test]
fn trust_gate_rejects_artifacts_that_would_overwrite_reviewed_inputs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write_source(
        root,
        "main.mm",
        "trusted atom boundary() -> i64 body: { 0 }",
    );
    let baseline = serde_json::to_vec(&empty_trust_baseline()).unwrap();
    let approvals = serde_json::to_vec(&trust_approval()).unwrap();
    std::fs::write(root.join("baseline.json"), &baseline).unwrap();
    for (flag, artifact, contents, format) in [
        (
            "--trust-baseline",
            "trust-inventory.json",
            &baseline,
            "json",
        ),
        ("--trust-approvals", "claimbook.json", &approvals, "both"),
        ("--trust-approvals", "CLAIMBOOK.md", &approvals, "md"),
    ] {
        let target = root.join(artifact);
        std::fs::write(&target, contents).unwrap();
        let path = format!("./{artifact}");
        let mut flags = vec!["--format", format];
        if flag == "--trust-approvals" {
            flags.extend(["--trust-baseline", "baseline.json"]);
        }
        flags.extend([flag, &path]);
        let output = claims(root, Path::new("main.mm"), &flags);
        assert_eq!(output.status.code(), Some(4), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("must not refer to"));
        assert_eq!(std::fs::read(&target).unwrap(), *contents);
        std::fs::remove_file(target).unwrap();
        assert!(!root.join("claimbook.json").exists());
        assert!(!root.join("CLAIMBOOK.md").exists());
    }
    #[cfg(unix)]
    {
        let target = root.join("trust-inventory.json");
        std::fs::hard_link(root.join("baseline.json"), &target).unwrap();
        let output = claims(
            root,
            Path::new("main.mm"),
            &["--trust-baseline", "baseline.json"],
        );
        assert_eq!(output.status.code(), Some(4), "{output:?}");
        assert_eq!(std::fs::read(target).unwrap(), baseline);
    }
}

#[cfg(unix)]
#[test]
fn trust_gate_rejects_symlinked_parent_directories() {
    let dir = tempfile::tempdir().unwrap();
    write_source(dir.path(), "main.mm", "atom clean() -> i64 body: { 0 }");
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, dir.path().join("alias")).unwrap();
    std::fs::write(
        real.join("baseline.json"),
        serde_json::to_vec(&empty_trust_baseline()).unwrap(),
    )
    .unwrap();
    std::fs::write(
        real.join("approvals.json"),
        serde_json::to_vec(&trust_approval()).unwrap(),
    )
    .unwrap();
    let check = |baseline, approvals| {
        claims(
            dir.path(),
            Path::new("main.mm"),
            &["--trust-baseline", baseline, "--trust-approvals", approvals],
        )
    };
    let valid = check("real/baseline.json", "./real/approvals.json");
    assert!(valid.status.success(), "{valid:?}");
    for (baseline, approvals) in [
        ("alias/baseline.json", "real/approvals.json"),
        ("real/baseline.json", "alias/approvals.json"),
    ] {
        let output = check(baseline, approvals);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("unsupported parent directory"));
    }
}

fn write_harvest(dir: &Path, name: &str, target: &str, result: i64) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(
        &path,
        serde_json::to_vec(&json!({
            "schema": "mumei.test-harvest/v1",
            "observations": [{
                "kind": "example",
                "target": target,
                "test": "observed_test",
                "file": "tests/test_claimbook.py",
                "line": 1,
                "args": {"x": 3},
                "result": result
            }]
        }))
        .expect("serialize harvest"),
    )
    .expect("write harvest");
    path
}

#[test]
fn controls_disabled_outputs_match_develop_goldens() {
    let dir = fresh_dir("controls_off_golden");
    copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let expected_json = include_bytes!("fixtures/claimbook_controls_off.json");
    assert_eq!(
        std::fs::read(out_dir.join("claimbook.json")).expect("read JSON"),
        expected_json
            .strip_suffix(b"\n")
            .expect("golden JSON has a repository-required trailing newline")
    );
    assert_eq!(
        std::fs::read(out_dir.join("CLAIMBOOK.md")).expect("read Markdown"),
        include_bytes!("fixtures/claimbook_controls_off.md")
    );
}

#[test]
fn controls_results_attach_to_claims_and_render_summary() {
    let dir = fresh_dir("controls_mixed");
    let source = write_source(
        &dir,
        "mixed.mm",
        "atom strong(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n\
         atom weak(x: i64, y: i64) -> i64\n\
         requires: x >= 0 && y >= 0;\n\
         ensures: result >= 0;\n\
         body: x + y + 1;\n",
    );
    let plain_out_dir = dir.join("plain");
    let plain_out_dir_arg = plain_out_dir.to_string_lossy().into_owned();
    let plain_output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &plain_out_dir_arg],
    );
    assert!(
        plain_output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&plain_output.stdout),
        String::from_utf8_lossy(&plain_output.stderr)
    );
    let plain_report = json_report(&plain_out_dir.join("claimbook.json"));

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &["--controls", "--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(without_discrimination(report.clone()), plain_report);
    for name in ["strong", "weak"] {
        let row = matrix_row(&report["assurance_matrix"], name, "negative_controls");
        assert_eq!(row["state"], "heuristic");
        assert_eq!(
            row["negative_controls"],
            atom(&report, name)["discrimination"]
        );
    }
    let strong = atom(&report, "strong")["discrimination"].clone();
    assert_eq!(strong["status"], "discriminating");
    assert_eq!(strong["survived"], 0);
    assert!(strong["killed"].as_u64().unwrap() > 0);
    let weak = atom(&report, "weak")["discrimination"].clone();
    assert_eq!(weak["status"], "weak");
    assert!(weak["surviving"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| id == "constant:1->0@2"));
    assert_eq!(
        report["summary"]["by_discrimination"],
        serde_json::json!({"discriminating": 1, "weak": 1})
    );

    let markdown = std::fs::read_to_string(out_dir.join("CLAIMBOOK.md")).expect("read Markdown");
    assert!(markdown.contains("Controls: discriminating=1, weak=1"));
    assert!(markdown.contains("| Controls |"));
    assert!(markdown.contains("discriminating 1/1"));
    assert!(markdown.contains("weak (1 survived)"));
}

#[test]
fn require_discriminating_gates_weak_and_accepts_strong_claims() {
    let weak_dir = fresh_dir("controls_gate_weak");
    let weak_source = write_source(
        &weak_dir,
        "weak.mm",
        "atom add(x: i64, y: i64) -> i64\n\
         requires: x >= 0 && y >= 0;\n\
         ensures: result >= 0;\n\
         body: x + y + 1;\n",
    );
    let weak_out = weak_dir.join("report");
    let weak_out_arg = weak_out.to_string_lossy().into_owned();
    let weak = claims(
        &weak_dir,
        &weak_source,
        &[
            "--require-discriminating",
            "--format",
            "both",
            "--out-dir",
            &weak_out_arg,
        ],
    );
    assert_eq!(weak.status.code(), Some(1));
    assert!(weak_out.join("claimbook.json").exists());
    assert!(weak_out.join("CLAIMBOOK.md").exists());
    let weak_stderr = String::from_utf8_lossy(&weak.stderr);
    assert!(weak_stderr.contains("add: controls weak"), "{weak_stderr}");
    assert!(weak_stderr.contains("constant:1->0@2"), "{weak_stderr}");

    let strong_dir = fresh_dir("controls_gate_strong");
    let strong_source = write_source(
        &strong_dir,
        "strong.mm",
        "atom add(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n",
    );
    let strong = claims(
        &strong_dir,
        &strong_source,
        &["--require-discriminating", "--format", "json"],
    );
    assert_eq!(
        strong.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&strong.stderr)
    );
}

#[test]
fn trusted_and_method_claims_attach_controls_by_name() {
    let trusted_dir = fresh_dir("controls_trusted");
    let trusted_source = write_source(
        &trusted_dir,
        "trusted.mm",
        "trusted atom external() -> i64\n\
         requires: true;\n\
         ensures: result == 7;\n\
         body: 7;\n",
    );
    let trusted_out = trusted_dir.join("report");
    let trusted_out_arg = trusted_out.to_string_lossy().into_owned();
    let trusted = claims(
        &trusted_dir,
        &trusted_source,
        &[
            "--require-discriminating",
            "--format",
            "json",
            "--out-dir",
            &trusted_out_arg,
        ],
    );
    assert_eq!(trusted.status.code(), Some(0));
    let trusted_report = json_report(&trusted_out.join("claimbook.json"));
    assert_eq!(
        atom(&trusted_report, "external")["discrimination"]["status"],
        "not_checked"
    );

    let method_dir = fresh_dir("controls_method");
    let method_source = copy_fixture(&method_dir, "claimbook_impl.mm", "impl.mm");
    let method_out = method_dir.join("report");
    let method_out_arg = method_out.to_string_lossy().into_owned();
    let method = claims(
        &method_dir,
        &method_source,
        &[
            "--controls",
            "--format",
            "json",
            "--out-dir",
            &method_out_arg,
        ],
    );
    assert_eq!(method.status.code(), Some(0));
    let method_report = json_report(&method_out.join("claimbook.json"));
    assert_ne!(
        atom(&method_report, "Point::get")["discrimination"]["status"],
        Value::Null
    );
}

#[test]
fn generic_instances_do_not_add_claims_when_controls_are_enabled() {
    let dir = fresh_dir("controls_generic_instance");
    let source = write_source(
        &dir,
        "generic.mm",
        "atom id<T>(x: T) -> T\n\
         requires: true;\n\
         ensures: result == x + 1;\n\
         body: x + 1;\n\
         atom main() -> i64\n\
         requires: true;\n\
         ensures: result == 4;\n\
         body: id<i64>(3);\n",
    );
    let plain_out_dir = dir.join("plain");
    let plain_out_dir_arg = plain_out_dir.to_string_lossy().into_owned();
    let plain = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &plain_out_dir_arg],
    );
    assert!(
        plain.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&plain.stdout),
        String::from_utf8_lossy(&plain.stderr)
    );

    let controls_out_dir = dir.join("controls");
    let controls_out_dir_arg = controls_out_dir.to_string_lossy().into_owned();
    let with_controls = claims(
        &dir,
        &source,
        &[
            "--controls",
            "--format",
            "json",
            "--out-dir",
            &controls_out_dir_arg,
        ],
    );
    assert!(
        with_controls.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&with_controls.stdout),
        String::from_utf8_lossy(&with_controls.stderr)
    );

    let plain_report = json_report(&plain_out_dir.join("claimbook.json"));
    let controls_report = json_report(&controls_out_dir.join("claimbook.json"));
    let claim_names = |report: &Value| {
        report["claims"]
            .as_array()
            .expect("claims array")
            .iter()
            .map(|claim| claim["atom"].as_str().expect("claim name").to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(claim_names(&controls_report), claim_names(&plain_report));
    assert_eq!(
        controls_report["summary"]["total"],
        plain_report["summary"]["total"]
    );
    assert_eq!(
        controls_report["summary"]["by_effective_grade"],
        plain_report["summary"]["by_effective_grade"]
    );
}

#[test]
fn discrimination_gate_combines_with_grade_gate_without_rejecting_trusted_controls() {
    let dir = fresh_dir("controls_grade_gate");
    let source = write_source(
        &dir,
        "trusted_helper.mm",
        "trusted atom trusted_helper() -> i64\n\
         requires: true;\n\
         ensures: result == 7;\n\
         body: 7;\n\
         atom caller() -> i64\n\
         requires: true;\n\
         ensures: result == 7;\n\
         body: trusted_helper();\n",
    );
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &[
            "--require-discriminating",
            "--require-grade",
            "G4",
            "--format",
            "both",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(out_dir.join("claimbook.json").exists());
    assert!(out_dir.join("CLAIMBOOK.md").exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("trusted_helper: effective G1"), "{stderr}");
    assert!(!stderr.contains("controls "), "{stderr}");
}

#[test]
fn max_mutants_caps_controls_and_invalid_usage_is_rejected() {
    let dir = fresh_dir("controls_cap");
    let source = write_source(
        &dir,
        "input.mm",
        "atom add(x: i64, y: i64) -> i64\n\
         requires: x >= 0 && y >= 0;\n\
         ensures: result >= 0;\n\
         body: x + y + 1;\n",
    );
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let capped = claims(
        &dir,
        &source,
        &[
            "--controls",
            "--max-mutants",
            "1",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(capped.status.code(), Some(0));
    assert_eq!(
        atom(&json_report(&out_dir.join("claimbook.json")), "add")["discrimination"]["tested"],
        1
    );

    let zero = claims(&dir, &source, &["--controls", "--max-mutants", "0"]);
    assert_eq!(zero.status.code(), Some(4));

    let missing_controls = claims(&dir, &source, &["--max-mutants", "1"]);
    assert_eq!(missing_controls.status.code(), Some(2));
}

#[test]
fn controls_reports_are_deterministic_and_read_only() {
    let dir = fresh_dir("controls_read_only");
    let source = write_source(
        &dir,
        "input.mm",
        "atom add(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n",
    );
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let before = files_under(&dir);
    let first = claims(
        &dir,
        &source,
        &["--controls", "--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        first.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    let first_json = std::fs::read(out_dir.join("claimbook.json")).expect("read first JSON report");
    let first_markdown =
        std::fs::read(out_dir.join("CLAIMBOOK.md")).expect("read first Markdown report");
    let second = claims(
        &dir,
        &source,
        &["--controls", "--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        second.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    assert!(!dir.join(".mumei_cache").exists());
    assert_eq!(
        std::fs::read(out_dir.join("claimbook.json")).expect("read second JSON report"),
        first_json
    );
    assert_eq!(
        std::fs::read(out_dir.join("CLAIMBOOK.md")).expect("read second Markdown report"),
        first_markdown
    );
    assert_eq!(
        files_under(&dir)
            .difference(&before)
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([
            PathBuf::from("report/claimbook.json"),
            PathBuf::from("report/CLAIMBOOK.md"),
        ])
    );
}

#[test]
fn certified_atoms_have_grades_freshness_and_deterministic_json() {
    let dir = fresh_dir("grades");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let cert = certify(&dir, &source);
    assert!(cert.exists());
    let generated_cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert).expect("read generated certificate"))
            .expect("parse generated certificate");
    let trusted_cert = generated_cert
        .atoms
        .iter()
        .find(|atom| atom.name == "trusted_value")
        .expect("trusted fixture certificate entry");
    assert_eq!(trusted_cert.status, status::TRUSTED);
    assert_eq!(trusted_cert.z3_check_result, status::Z3_SKIPPED);

    let out_dir = dir.join("report");
    let output_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &["--format", "both", "--out-dir", &output_dir_arg],
    );
    assert!(
        output.status.success(),
        "claims failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let json_path = out_dir.join("claimbook.json");
    let markdown_path = out_dir.join("CLAIMBOOK.md");
    let report = json_report(&json_path);
    assert_eq!(report["schema"], "mumei.claimbook/v1");
    assert_eq!(atom(&report, "verified_value")["grade"], "G4");
    assert_eq!(
        atom(&report, "verified_value")["grade_label"],
        "machine-sealed"
    );
    assert_eq!(atom(&report, "verified_value")["freshness"], "fresh");
    assert_eq!(atom(&report, "trusted_value")["grade"], "G1");
    assert_eq!(atom(&report, "trusted_value")["freshness"], "fresh");
    assert_eq!(atom(&report, "trusted_value")["evidence_kind"], "trusted");
    assert_eq!(
        atom(&report, "trusted_value")["reason"],
        "the contract is marked trusted; its body is not checked"
    );
    assert_eq!(atom(&report, "failing_value")["grade"], "G0");
    assert_eq!(atom(&report, "failing_value")["freshness"], "fresh");
    let names = report["claims"]
        .as_array()
        .expect("claims array")
        .iter()
        .map(|claim| claim["atom"].as_str().expect("atom string"))
        .collect::<Vec<_>>();
    assert_eq!(names, ["failing_value", "trusted_value", "verified_value"]);
    assert!(std::fs::read_to_string(&markdown_path)
        .expect("read markdown")
        .contains("# Claim Book"));

    let first_bytes = std::fs::read(&json_path).expect("read first JSON");
    let cert_arg = cert.to_string_lossy().into_owned();
    let repeated = claims(
        &dir,
        &source,
        &[
            "--cert",
            &cert_arg,
            "--format",
            "json",
            "--out-dir",
            &output_dir_arg,
        ],
    );
    assert!(repeated.status.success());
    assert_eq!(
        first_bytes,
        std::fs::read(json_path).expect("read repeated JSON")
    );
}

#[test]
fn upper_summary_separates_checked_assumed_unchecked_and_unsupported_layers() {
    let dir = fresh_dir("upper_summary_states");
    let source = copy_fixture(&dir, "claimbook_upper_states.mm", "main.mm");
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let upper = &report["summary"]["upper"];
    assert_eq!(upper["schema"], "mumei.claimbook-upper-summary/v2");
    assert_eq!(
        upper["source_contract_claims"]["checked"]["targets"],
        json!(["verified_value"])
    );
    assert_eq!(
        upper["source_contract_claims"]["assumed"]["targets"],
        json!(["trusted_value"])
    );
    assert_eq!(
        upper["source_contract_claims"]["unchecked"]["targets"],
        json!(["failing_value"])
    );
    assert_eq!(
        upper["source_contract_claims"]["unsupported"]["targets"],
        json!(["unsupported_semantics"])
    );
    for layer in ["hir", "llvm_ir", "object", "executable"] {
        assert_eq!(upper["layers"][layer]["status"], "unsupported", "{layer}");
    }
    assert_eq!(
        upper["layers"]["runtime_observation"]["status"],
        "unsupported"
    );
    assert_eq!(
        upper["assurance_properties"]["termination"]["status"],
        "unchecked"
    );
    assert_eq!(
        upper["assurance_properties"]["progress"]["status"],
        "unchecked"
    );
    assert_eq!(
        upper["assurance_properties"]["resource_failure"]["status"],
        "unsupported"
    );
    assert_eq!(
        upper["assurance_properties"]["vacuity"]["status"],
        "unchecked"
    );
    assert_eq!(
        upper["assurance_properties"]["panic_abort"]["status"],
        "unsupported"
    );
    assert!(upper["assurance_properties"]["progress"]["detail"]
        .as_str()
        .expect("progress detail")
        .contains("not_checked=4"));
    assert_eq!(upper["trust_boundaries"]["count"], 1);
    assert_eq!(upper["freshness"]["status"], "fresh");
    assert_eq!(upper["consumer_recheck"]["status"], "available");
    assert_eq!(upper["consumer_recheck"]["input"], "main.mm");
    assert!(upper["boundary"]
        .as_str()
        .expect("boundary string")
        .contains("does not replace detailed evidence"));

    let markdown = std::fs::read_to_string(out_dir.join("CLAIMBOOK.md")).expect("read Markdown");
    assert!(markdown.contains("## Assurance upper summary"));
    assert!(markdown.contains("| checked | 1 |"));
    assert!(markdown.contains("| assumed | 1 |"));
    assert!(markdown.contains("| unchecked | 1 |"));
    assert!(markdown.contains("| hir | unsupported |"));
    assert!(markdown.contains("does not replace detailed evidence"));
}

#[test]
fn upper_summary_projects_cover_success_progress_and_outside_model_boundaries() {
    let dir = fresh_dir("upper_summary_cover_success");
    let source = write_source(
        &dir,
        "main.mm",
        "atom pick(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let properties = &report["summary"]["upper"]["assurance_properties"];

    assert_eq!(properties["progress"]["status"], "checked");
    assert_eq!(
        properties["progress"]["states"]["checked"]["targets"],
        json!(["pick"])
    );
    assert!(properties["progress"]["detail"]
        .as_str()
        .expect("progress detail")
        .contains("exists=1"));
    assert!(properties["progress"]["detail"]
        .as_str()
        .expect("progress detail")
        .contains("reached=1"));
    assert_eq!(properties["termination"]["status"], "checked");
    assert_eq!(
        properties["termination"]["states"]["checked"]["targets"],
        json!(["pick"])
    );
    assert!(properties["termination"]["detail"]
        .as_str()
        .expect("termination detail")
        .contains("proven=1"));
    assert_eq!(properties["resource_failure"]["status"], "unsupported");
    assert_eq!(properties["panic_abort"]["status"], "unsupported");
    assert_eq!(properties["vacuity"]["status"], "unchecked");

    let markdown = std::fs::read_to_string(out_dir.join("CLAIMBOOK.md")).expect("read Markdown");
    assert!(markdown.contains("| progress | checked |"));
    assert!(markdown.contains("does not replace detailed evidence"));
}

#[test]
fn upper_summary_projects_contradiction_as_negative_progress_and_vacuity_evidence() {
    let dir = fresh_dir("upper_summary_contradiction");
    let source = write_source(
        &dir,
        "main.mm",
        "atom impossible(x: i64) -> i64\n\
         requires: false;\n\
         ensures: result == x;\n\
         body: x;\n",
    );
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let properties = &report["summary"]["upper"]["assurance_properties"];

    assert_eq!(properties["progress"]["status"], "inconsistent");
    assert_eq!(
        properties["progress"]["states"]["inconsistent"]["targets"],
        json!(["impossible"])
    );
    assert!(properties["progress"]["detail"]
        .as_str()
        .expect("progress detail")
        .contains("impossible=1"));
    assert_eq!(properties["vacuity"]["status"], "inconsistent");
    assert!(properties["vacuity"]["detail"]
        .as_str()
        .expect("vacuity detail")
        .contains("vacuous=1"));
}

#[test]
fn upper_summary_projects_unreachable_cover_as_negative_progress_evidence() {
    let dir = fresh_dir("upper_summary_unreachable_cover");
    let source = write_source(
        &dir,
        "main.mm",
        "atom pick(x: i64) -> i64\n\
         requires: x == 0;\n\
         ensures: result == x;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let progress = &report["summary"]["upper"]["assurance_properties"]["progress"];

    assert_eq!(progress["status"], "inconsistent");
    assert_eq!(
        progress["states"]["inconsistent"]["targets"],
        json!(["pick"])
    );
    assert!(progress["detail"]
        .as_str()
        .expect("progress detail")
        .contains("unreachable=1"));
}

#[test]
fn upper_summary_projects_killed_mutation_controls_as_scoped_non_vacuity() {
    let dir = fresh_dir("upper_summary_not_vacuous");
    let source = write_source(
        &dir,
        "main.mm",
        "atom add(x: i64, y: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x + y;\n\
         body: x + y;\n",
    );
    let verify = run_in(
        &dir,
        &[
            "verify",
            "--proof-cert",
            source.to_str().expect("source path is UTF-8"),
            "--enable-vacuity-check",
        ],
    );
    assert!(
        verify.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let vacuity = &report["summary"]["upper"]["assurance_properties"]["vacuity"];

    assert_eq!(vacuity["status"], "checked");
    assert_eq!(vacuity["states"]["checked"]["targets"], json!(["add"]));
    assert!(vacuity["detail"]
        .as_str()
        .expect("vacuity detail")
        .contains("not_vacuous=1"));
    assert!(vacuity["detail"]
        .as_str()
        .expect("vacuity detail")
        .contains("tested mutation operators"));
}

#[test]
fn upper_summary_does_not_project_stale_positive_progress_as_current() {
    let dir = fresh_dir("upper_summary_stale_assurance");
    let source = write_source(
        &dir,
        "main.mm",
        "atom pick(x: i64) -> i64\n\
         requires: x >= 0;\n\
         ensures: result == x;\n\
         cover \"positive\": x > 0;\n\
         body: x;\n",
    );
    certify(&dir, &source);
    let original = std::fs::read_to_string(&source).expect("read source");
    let edited = original.replacen("ensures: result == x;", "ensures: result >= x;", 1);
    assert_ne!(original, edited);
    std::fs::write(&source, edited).expect("write stale source");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let progress = &report["summary"]["upper"]["assurance_properties"]["progress"];

    assert_eq!(progress["status"], "unchecked");
    assert!(progress["states"].get("checked").is_none());
    assert_eq!(progress["states"]["unchecked"]["targets"], json!(["pick"]));
    assert!(progress["detail"]
        .as_str()
        .expect("progress detail")
        .contains("unusable atoms=1"));
    assert!(!progress["detail"]
        .as_str()
        .expect("progress detail")
        .contains("exists=1"));
}

#[test]
fn upper_summary_marks_stale_freshness_without_mixing_it_into_checked_claims() {
    let dir = fresh_dir("upper_summary_stale");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    certify(&dir, &source);
    let original = std::fs::read_to_string(&source).expect("read source");
    let drifted = original.replacen(
        "ensures: result == x;\n  body: x;",
        "ensures: result >= x;\n  body: x;",
        1,
    );
    assert_ne!(original, drifted);
    std::fs::write(&source, drifted).expect("write drifted source");
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let upper = &report["summary"]["upper"];
    assert_eq!(upper["freshness"]["status"], "stale");
    assert_eq!(upper["freshness"]["by_freshness"]["drifted"], 1);
    let unchecked = upper["source_contract_claims"]["unchecked"]["targets"]
        .as_array()
        .expect("unchecked targets");
    assert!(unchecked.iter().any(|target| target == "verified_value"));
    assert!(unchecked.iter().any(|target| target == "failing_value"));
    assert_eq!(
        upper["source_contract_claims"]["checked"]["targets"],
        json!([])
    );
    assert_eq!(
        upper["source_contract_claims"]["assumed"]["targets"],
        json!(["trusted_value"])
    );
    let markdown = std::fs::read_to_string(out_dir.join("CLAIMBOOK.md")).expect("read Markdown");
    assert!(markdown.contains("Freshness: stale."));
}

#[test]
fn upper_summary_distinguishes_dependency_freshness_from_source_freshness() {
    let dir = fresh_dir("upper_summary_dependency");
    let source = write_source(
        &dir,
        "main.mm",
        "atom callee(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n\n\
         atom caller(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: callee(x);\n",
    );
    certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let initial_output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        initial_output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&initial_output.stdout),
        String::from_utf8_lossy(&initial_output.stderr)
    );
    let initial = json_report(&out_dir.join("claimbook.json"));
    let initial_dependency = &initial["summary"]["upper"]["dependency_freshness"];
    assert_eq!(initial_dependency["status"], "fresh");
    assert_eq!(
        initial_dependency["states"]["fresh"]["targets"],
        json!(["caller"])
    );
    assert_eq!(
        initial_dependency["states"]["not_applicable"]["targets"],
        json!(["callee"])
    );
    assert_eq!(
        initial["summary"]["upper"]["source_contract_claims"]["checked"]["targets"],
        json!(["callee", "caller"])
    );

    let original = std::fs::read_to_string(&source).expect("read source");
    let edited = original.replacen("ensures: result == x;", "ensures: result >= x;", 1);
    assert_ne!(original, edited);
    std::fs::write(&source, edited).expect("write dependency edit");
    let stale_output = claims(
        &dir,
        Path::new("main.mm"),
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(
        stale_output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&stale_output.stdout),
        String::from_utf8_lossy(&stale_output.stderr)
    );
    let stale = json_report(&out_dir.join("claimbook.json"));
    let dependency = &stale["summary"]["upper"]["dependency_freshness"];
    assert_eq!(dependency["status"], "stale");
    assert_eq!(dependency["states"]["stale"]["targets"], json!(["caller"]));
    assert_eq!(
        dependency["states"]["not_applicable"]["targets"],
        json!(["callee"])
    );
    assert_eq!(stale["summary"]["upper"]["freshness"]["status"], "stale");
}

#[test]
fn source_edits_new_atoms_removed_atoms_and_certificate_edits_are_reported() {
    let dir = fresh_dir("freshness");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let cert_path = certify(&dir, &source);
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();

    let initial = std::fs::read_to_string(&source).expect("read source");
    let initial_report = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(initial_report.status.success());
    let initial_hash = atom(
        &json_report(&out_dir.join("claimbook.json")),
        "verified_value",
    )["content_hash"]
        .clone();

    let comment_and_whitespace = format!(
        "// formatting-only change\n\n{}",
        initial.replace("  requires:", "    requires:")
    );
    std::fs::write(&source, &comment_and_whitespace).expect("write comment and whitespace edit");
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(atom(&report, "verified_value")["freshness"], "fresh");
    assert_eq!(
        atom(&report, "verified_value")["content_hash"],
        initial_hash,
        "comment and indentation-only edits preserve the content hash"
    );

    let edited = initial.replacen(
        "ensures: result == x;\n  body: x;",
        "ensures: result >= x;\n  body: x;",
        1,
    );
    assert_ne!(initial, edited);
    std::fs::write(&source, &edited).expect("edit verified source");
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(atom(&report, "verified_value")["freshness"], "drifted");
    assert_eq!(atom(&report, "verified_value")["effective_grade"], "G0");
    assert_eq!(atom(&report, "trusted_value")["freshness"], "fresh");

    std::fs::write(&source, &initial).expect("restore original source");
    let with_new_atom = format!(
        "{initial}\natom added_later() -> i64\n  requires: true;\n  ensures: result == 7;\n  body: 7;\n"
    );
    std::fs::write(&source, &with_new_atom).expect("add atom without certification");
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(atom(&report, "added_later")["freshness"], "uncertified");
    assert_eq!(atom(&report, "added_later")["effective_grade"], "G0");

    let without_failed = with_new_atom.replace(
        "atom failing_value(x: i64) -> i64\n  requires: true;\n  ensures: result == x + 1;\n  body: x;\n",
        "",
    );
    std::fs::write(&source, without_failed).expect("remove certified atom");
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert!(report["orphaned_entries"]
        .as_array()
        .expect("orphaned entries")
        .iter()
        .any(|entry| entry["atom"] == "failing_value"));

    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    cert.atoms[0].status = status::FAILED.to_string();
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize modified certificate"),
    )
    .expect("write modified certificate");
    std::fs::write(&source, &initial).expect("restore source before integrity check");
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(report["certificate_integrity"], "mismatch");
    assert!(report["claims"]
        .as_array()
        .expect("claims array")
        .iter()
        .all(|claim| claim["freshness"] == "drifted"));
}

#[test]
fn formats_output_directories_and_missing_certificates_are_handled() {
    let dir = fresh_dir("formats");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    assert!(!source.with_extension("proof.json").exists());
    let json_dir = dir.join("json-output");
    let json_dir_arg = json_dir.to_string_lossy().into_owned();
    let json_output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &json_dir_arg],
    );
    assert!(json_output.status.success());
    assert!(json_dir.join("claimbook.json").exists());
    assert!(!json_dir.join("CLAIMBOOK.md").exists());
    let missing_cert_report = json_report(&json_dir.join("claimbook.json"));
    let missing_claims = missing_cert_report["claims"]
        .as_array()
        .expect("claims array");
    assert!(missing_claims.iter().all(|claim| {
        claim["freshness"] == "uncertified"
            && claim["grade"] == "G0"
            && claim["effective_grade"] == "G0"
    }));

    let md_dir = dir.join("md-output");
    let md_dir_arg = md_dir.to_string_lossy().into_owned();
    let md_output = claims(&dir, &source, &["--format", "md", "--out-dir", &md_dir_arg]);
    assert!(md_output.status.success());
    assert!(md_dir.join("CLAIMBOOK.md").exists());
    assert!(!md_dir.join("claimbook.json").exists());

    let both_dir = dir.join("both-output");
    let both_dir_arg = both_dir.to_string_lossy().into_owned();
    let both_output = claims(
        &dir,
        &source,
        &["--format", "both", "--out-dir", &both_dir_arg],
    );
    assert!(both_output.status.success());
    assert!(both_dir.join("CLAIMBOOK.md").exists());
    assert!(both_dir.join("claimbook.json").exists());
}

#[test]
fn observations_lift_g2_gate_claims_and_reject_invalid_harvests() {
    let dir = fresh_dir("observations");
    let source = write_source(
        &dir,
        "observed.mm",
        "atom identity(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n",
    );
    let harvest = write_harvest(&dir, "consistent.json", "identity", 3);
    let harvest_arg = harvest.to_string_lossy().into_owned();
    let output_dir = dir.join("observed-report");
    let output_dir_arg = output_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &[
            "--observations",
            &harvest_arg,
            "--require-grade",
            "G2",
            "--format",
            "json",
            "--out-dir",
            &output_dir_arg,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&output_dir.join("claimbook.json"));
    let identity = atom(&report, "identity");
    assert_eq!(identity["grade"], "G2");
    assert_eq!(identity["effective_grade"], "G2");
    assert_eq!(identity["evidence_kind"], "observation");
    assert_eq!(
        identity["reason"],
        "current test observations agree with the contract (previously G0 none: no current certificate entry exists)"
    );
    assert_eq!(identity["observation"]["status"], "supported");
    assert_eq!(report["summary"]["by_observation"]["supported"], 1);
    assert_eq!(
        report["summary"]["upper"]["layers"]["runtime_observation"]["status"],
        "unchecked"
    );
    assert_eq!(
        report["summary"]["upper"]["source_contract_claims"]["checked"]["targets"],
        json!([])
    );
    assert_eq!(
        report["summary"]["upper"]["source_contract_claims"]["unchecked"]["targets"],
        json!(["identity"])
    );

    let markdown_dir = dir.join("markdown-report");
    let markdown_dir_arg = markdown_dir.to_string_lossy().into_owned();
    let markdown = claims(
        &dir,
        &source,
        &[
            "--observations",
            &harvest_arg,
            "--format",
            "md",
            "--out-dir",
            &markdown_dir_arg,
        ],
    );
    assert!(markdown.status.success());
    let markdown = std::fs::read_to_string(markdown_dir.join("CLAIMBOOK.md"))
        .expect("read Claim Book Markdown");
    assert!(markdown.contains(
        "| Atom | Own grade | Freshness | Evidence | Reason | Limiting premises | Observation |"
    ));
    assert!(markdown.contains("| supported |"));
    assert!(markdown.contains("| Observation | Count |"));

    let contradicting_harvest = write_harvest(&dir, "contradicting.json", "identity", 5);
    let contradicting_harvest_arg = contradicting_harvest.to_string_lossy().into_owned();
    let rejected_dir = dir.join("rejected-report");
    let rejected_dir_arg = rejected_dir.to_string_lossy().into_owned();
    let rejected = claims(
        &dir,
        &source,
        &[
            "--observations",
            &contradicting_harvest_arg,
            "--require-grade",
            "G2",
            "--format",
            "json",
            "--out-dir",
            &rejected_dir_arg,
        ],
    );
    assert_eq!(rejected.status.code(), Some(1));
    let rejected_report = json_report(&rejected_dir.join("claimbook.json"));
    let identity = atom(&rejected_report, "identity");
    assert_eq!(identity["grade"], "G0");
    assert_eq!(identity["observation"]["status"], "contradicted");
    assert_eq!(
        rejected_report["summary"]["upper"]["layers"]["runtime_observation"]["status"],
        "inconsistent"
    );
    assert_eq!(
        rejected_report["summary"]["upper"]["source_contract_claims"]["inconsistent"]["targets"],
        json!(["identity"])
    );

    let missing_harvest = dir.join("missing.json");
    let missing_harvest_arg = missing_harvest.to_string_lossy().into_owned();
    let missing = claims(&dir, &source, &["--observations", &missing_harvest_arg]);
    assert_eq!(missing.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("❌"));

    let invalid_harvest = dir.join("invalid.json");
    std::fs::write(&invalid_harvest, "{").expect("write invalid harvest");
    let invalid_harvest_arg = invalid_harvest.to_string_lossy().into_owned();
    let invalid = claims(&dir, &source, &["--observations", &invalid_harvest_arg]);
    assert_eq!(invalid.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("❌"));
}

#[test]
fn uncertified_caller_observation_respects_unobserved_callee_grade_gate() {
    let dir = fresh_dir("observed_dependency");
    let source = write_source(
        &dir,
        "dependency.mm",
        "atom callee(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: x;\n\
         atom caller(x: i64) -> i64\n\
         requires: true;\n\
         ensures: result == x;\n\
         body: callee(x);\n",
    );
    let harvest = write_harvest(&dir, "caller.json", "caller", 3);
    let harvest_arg = harvest.to_string_lossy().into_owned();
    let output_dir = dir.join("report");
    let output_dir_arg = output_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &[
            "--observations",
            &harvest_arg,
            "--require-grade",
            "G2",
            "--format",
            "json",
            "--out-dir",
            &output_dir_arg,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&output_dir.join("claimbook.json"));
    let caller = atom(&report, "caller");
    assert_eq!(caller["grade"], "G2");
    assert_eq!(caller["effective_grade"], "G0");
    assert_eq!(caller["observation"]["status"], "supported");
    assert_eq!(caller["dependencies"], serde_json::json!(["callee"]));
    assert_eq!(
        caller["limiting_premises"],
        serde_json::json!([{
            "kind": "dependency",
            "name": "callee",
            "grade": "G0"
        }])
    );
    let callee = atom(&report, "callee");
    assert_eq!(callee["grade"], "G0");
    assert_eq!(callee["effective_grade"], "G0");
}

#[test]
fn an_explicit_missing_certificate_returns_exit_four() {
    let dir = fresh_dir("missing_explicit_cert");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let missing_cert = dir.join("missing.proof.json");
    let missing_cert_arg = missing_cert.to_string_lossy().into_owned();
    let output = claims(&dir, &source, &["--cert", &missing_cert_arg]);

    assert_eq!(
        output.status.code(),
        Some(4),
        "claims should fail for an explicit missing certificate\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains(&format!(
        "❌ Proof certificate not found: {missing_cert_arg}"
    )));
}

#[test]
fn dependency_and_assumption_evidence_propagate_and_grade_gate_writes_reports() {
    let dir = fresh_dir("propagation");
    let source = copy_fixture(&dir, "claimbook_propagation.mm", "main.mm");
    let cert_path = certify(&dir, &source);
    let cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    let caller_certificate = cert
        .atoms
        .iter()
        .find(|entry| entry.name == "trusted_caller")
        .expect("caller certificate");
    assert_eq!(
        caller_certificate.dependencies,
        vec!["trusted_leaf".to_string()]
    );

    let gate_g4_dir = dir.join("gate-g4");
    let gate_g4_dir_arg = gate_g4_dir.to_string_lossy().into_owned();
    let gate_g4 = claims(
        &dir,
        &source,
        &[
            "--require-grade",
            "G4",
            "--format",
            "both",
            "--out-dir",
            &gate_g4_dir_arg,
        ],
    );
    assert_eq!(gate_g4.status.code(), Some(1));
    assert!(gate_g4_dir.join("claimbook.json").exists());
    assert!(gate_g4_dir.join("CLAIMBOOK.md").exists());
    let report = json_report(&gate_g4_dir.join("claimbook.json"));
    assert_eq!(atom(&report, "trusted_caller")["effective_grade"], "G1");
    assert_eq!(
        atom(&report, "trusted_caller")["limiting_premises"],
        serde_json::json!([{
            "kind": "dependency",
            "name": "trusted_leaf",
            "grade": "G1"
        }])
    );
    assert!(atom(&report, "trusted_caller")["limiting_premises"][0]
        .get("matched_from")
        .is_none());
    assert_eq!(atom(&report, "assumed_contract")["effective_grade"], "G1");
    assert_eq!(
        atom(&report, "assumed_contract")["limiting_premises"],
        serde_json::json!([{
            "kind": "assumed_clause",
            "name": "x > 0",
            "grade": "G1"
        }])
    );
    assert_eq!(
        report["trusted_base"]["trusted_atoms"],
        serde_json::json!(["trusted_leaf"])
    );
    assert_eq!(
        report["trusted_base"]["assumed_clauses"],
        serde_json::json!([{
            "atom": "assumed_contract",
            "clause": "requires: x > 0"
        }])
    );
    let gate_error = String::from_utf8_lossy(&gate_g4.stderr);
    assert!(gate_error.contains("trusted_leaf: effective G1 (vouched), required G4; limiting: -"));
    assert!(gate_error.contains(
        "trusted_caller: effective G1 (vouched), required G4; limiting: dependency trusted_leaf (G1)"
    ));
    assert!(gate_error.contains(
        "assumed_contract: effective G1 (vouched), required G4; limiting: assumed_clause x > 0 (G1)"
    ));

    for required_grade in ["G1", "G0"] {
        let out_dir = dir.join(format!("gate-{required_grade}"));
        let out_dir_arg = out_dir.to_string_lossy().into_owned();
        let output = claims(
            &dir,
            &source,
            &[
                "--require-grade",
                required_grade,
                "--format",
                "json",
                "--out-dir",
                &out_dir_arg,
            ],
        );
        assert!(
            output.status.success(),
            "grade gate {required_grade} failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(out_dir.join("claimbook.json").exists());
    }

    let invalid_grade = claims(&dir, &source, &["--require-grade", "G6"]);
    assert_eq!(invalid_grade.status.code(), Some(2));
}

#[test]
fn incomparable_certificate_integrity_does_not_downgrade_current_evidence() {
    let dir = fresh_dir("incomparable");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let cert_path = certify(&dir, &source);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    cert.mumei_version = "another-version".to_string();
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize version-mismatched certificate"),
    )
    .expect("write version-mismatched certificate");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(report["certificate_integrity"], "incomparable_version");
    assert_eq!(atom(&report, "verified_value")["freshness"], "fresh");
    assert_eq!(atom(&report, "verified_value")["effective_grade"], "G4");
    assert_eq!(atom(&report, "trusted_value")["effective_grade"], "G1");
}

#[test]
fn impl_methods_use_qualified_atom_names() {
    let dir = fresh_dir("impl");
    let source = copy_fixture(&dir, "claimbook_impl.mm", "impl.mm");
    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(output.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    assert_eq!(report["claims"].as_array().expect("claims array").len(), 1);
    assert_eq!(report["claims"][0]["atom"], "Point::get");
}

#[test]
fn complete_gate_preserves_certified_claims_and_report_bytes() {
    let dir = fresh_dir("complete_real_chain");
    let source = write_source(
        &dir,
        "main.mm",
        "atom leaf(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: x;\n\
         atom middle(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: leaf(x);\n\
         atom root(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: middle(x);\n",
    );
    certify(&dir, &source);
    let plain = dir.join("plain");
    let gated = dir.join("gated");
    for (out, flags) in [
        (&plain, vec!["--require-grade", "G4"]),
        (&gated, vec!["--require-grade", "G4", "--require-complete"]),
    ] {
        let mut args = flags;
        args.extend(["--out-dir", out.to_str().unwrap()]);
        let output = claims(&dir, &source, &args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let report = json_report(&gated.join("claimbook.json"));
    assert_eq!(atom(&report, "root")["dependencies"], json!(["middle"]));
    assert_eq!(atom(&report, "middle")["dependencies"], json!(["leaf"]));
    for file in ["claimbook.json", "CLAIMBOOK.md"] {
        assert_eq!(
            std::fs::read(plain.join(file)).unwrap(),
            std::fs::read(gated.join(file)).unwrap()
        );
    }
    let all_gates = claims(
        &dir,
        &source,
        &[
            "--require-grade",
            "G4",
            "--require-discriminating",
            "--require-complete",
            "--out-dir",
            gated.to_str().unwrap(),
        ],
    );
    assert!(
        all_gates.status.success(),
        "{}",
        String::from_utf8_lossy(&all_gates.stderr)
    );
}

#[test]
fn complete_gate_follows_existing_dependency_closure_without_lowering_grades() {
    let dir = fresh_dir("complete_graphs");
    let source = write_source(
        &dir,
        "main.mm",
        "atom a() -> i64\nrequires: true;\nensures: result == 7;\nbody: 7;\n\
         atom b() -> i64\nrequires: true;\nensures: result == 7;\nbody: 7;\n\
         atom c() -> i64\nrequires: true;\nensures: result == 7;\nbody: 7;\n",
    );
    let cert_path = certify(&dir, &source);
    let original: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).unwrap()).unwrap();
    for (label, graph, expected_incomplete) in [
        ("closed_chain", [vec!["b"], vec!["c"], vec![]], vec![]),
        ("direct", [vec!["missing"], vec![], vec![]], vec!["a"]),
        (
            "transitive",
            [vec!["b"], vec!["missing"], vec![]],
            vec!["a", "b"],
        ),
        ("cycle", [vec!["b"], vec!["a"], vec![]], vec![]),
        (
            "cycle_missing",
            [vec!["b"], vec!["a", "missing"], vec![]],
            vec!["a", "b"],
        ),
        ("self", [vec!["a"], vec![], vec![]], vec![]),
        (
            "self_missing",
            [vec!["a", "missing"], vec![], vec![]],
            vec!["a"],
        ),
        ("builtin_name", [vec!["len"], vec![], vec![]], vec!["a"]),
    ] {
        let mut cert = original.clone();
        for (name, dependencies) in ["a", "b", "c"].into_iter().zip(graph) {
            cert.atoms
                .iter_mut()
                .find(|entry| entry.name == name)
                .unwrap()
                .dependencies = dependencies.into_iter().map(str::to_string).collect();
        }
        refresh_certificate_integrity(&mut cert);
        std::fs::write(&cert_path, serde_json::to_vec_pretty(&cert).unwrap()).unwrap();
        let plain = dir.join(format!("{label}_plain"));
        let gated = dir.join(format!("{label}_gated"));
        let baseline = claims(
            &dir,
            &source,
            &[
                "--require-grade",
                "G4",
                "--out-dir",
                plain.to_str().unwrap(),
            ],
        );
        assert!(
            baseline.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&baseline.stderr)
        );
        let output = claims(
            &dir,
            &source,
            &[
                "--require-grade",
                "G4",
                "--require-complete",
                "--out-dir",
                gated.to_str().unwrap(),
            ],
        );
        assert_eq!(
            output.status.code(),
            Some(i32::from(!expected_incomplete.is_empty())),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = json_report(&gated.join("claimbook.json"));
        for name in ["a", "b", "c"] {
            assert_eq!(
                atom(&report, name)["effective_grade"],
                "G4",
                "{label}/{name}"
            );
            assert_eq!(
                atom(&report, name)["effective_grade_complete"],
                !expected_incomplete.contains(&name),
                "{label}/{name}"
            );
        }
        for file in ["claimbook.json", "CLAIMBOOK.md"] {
            assert_eq!(
                std::fs::read(plain.join(file)).unwrap(),
                std::fs::read(gated.join(file)).unwrap(),
                "{label}/{file}"
            );
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if label == "transitive" {
            assert!(
                stderr.contains("a: dependency coverage is incomplete; incomplete dependencies: b")
            );
            assert!(stderr.contains(
                "b: dependency coverage is incomplete; unresolved dependencies: missing"
            ));
        }
        if label == "builtin_name" {
            assert!(stderr.contains("unresolved dependencies: len"));
        }
    }
}

#[test]
fn complete_gate_rejects_empty_claims_only_when_requested_and_writes_each_format() {
    for format in ["json", "md", "both"] {
        let dir = fresh_dir("complete_empty");
        let source = write_source(&dir, "empty.mm", "// No claims in this source.\n");
        let plain = claims(
            &dir,
            &source,
            &["--require-grade", "G4", "--format", format],
        );
        assert!(
            plain.status.success(),
            "{}",
            String::from_utf8_lossy(&plain.stderr)
        );
        let out = dir.join("gated");
        let output = claims(
            &dir,
            &source,
            &[
                "--require-complete",
                "--format",
                format,
                "--out-dir",
                out.to_str().unwrap(),
            ],
        );
        assert_eq!(output.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&output.stderr).contains("requires at least one claim"));
        assert_eq!(out.join("claimbook.json").exists(), format != "md");
        assert_eq!(out.join("CLAIMBOOK.md").exists(), format != "json");
    }
}

#[test]
fn complete_gate_does_not_imply_grade_or_discriminating_controls() {
    let dir = fresh_dir("complete_other_gates");
    let source = write_source(
        &dir,
        "weak.mm",
        "atom weak(x: i64) -> i64\nrequires: x >= 0 && x <= 10;\nensures: result >= 0;\nbody: x + 1;\n",
    );
    for (flags, expected) in [
        (vec!["--require-complete"], 0),
        (vec!["--require-complete", "--require-grade", "G4"], 1),
        (vec!["--require-complete", "--require-discriminating"], 1),
        (
            vec![
                "--require-complete",
                "--require-grade",
                "G4",
                "--require-discriminating",
            ],
            1,
        ),
    ] {
        let output = claims(&dir, &source, &flags);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = json_report(&dir.join("claimbook.json"));
        assert_eq!(atom(&report, "weak")["effective_grade_complete"], true);
        assert_eq!(atom(&report, "weak")["effective_grade"], "G0");
        if flags.contains(&"--require-grade") {
            assert!(String::from_utf8_lossy(&output.stderr).contains("effective G0"));
        }
        if flags.contains(&"--require-discriminating") {
            assert!(String::from_utf8_lossy(&output.stderr).contains("controls weak"));
        }
    }
    let cert_path = certify(&dir, &source);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).unwrap()).unwrap();
    cert.atoms
        .iter_mut()
        .find(|entry| entry.name == "weak")
        .unwrap()
        .dependencies = vec!["missing".to_string()];
    refresh_certificate_integrity(&mut cert);
    std::fs::write(&cert_path, serde_json::to_vec_pretty(&cert).unwrap()).unwrap();
    let output = claims(
        &dir,
        &source,
        &[
            "--require-complete",
            "--require-grade",
            "G5",
            "--require-discriminating",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    for diagnostic in [
        "unresolved dependencies: missing",
        "required G5",
        "controls weak",
    ] {
        assert!(
            stderr.contains(diagnostic),
            "missing {diagnostic}: {stderr}"
        );
    }
}

#[test]
fn complete_gate_preserves_input_and_output_error_exit_codes() {
    let dir = fresh_dir("complete_errors");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let invalid_cert = write_source(&dir, "invalid.json", "{");
    let invalid_source = write_source(&dir, "invalid.mm", "atom");
    let missing_source = dir.join("missing.mm");
    let missing_cert = dir.join("missing.json");
    let invalid_out = write_source(&dir, "not_a_directory", "file");
    for (input, args, expected) in [
        (&source, vec!["--cert", invalid_cert.to_str().unwrap()], 4),
        (&source, vec!["--cert", missing_cert.to_str().unwrap()], 4),
        (&invalid_source, vec![], 4),
        (&missing_source, vec![], 4),
        (&source, vec!["--out-dir", invalid_out.to_str().unwrap()], 5),
        (&source, vec!["--require-grade", "G6"], 2),
    ] {
        let mut flags = args;
        flags.push("--require-complete");
        let output = claims(&dir, input, &flags);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(!dir.join("claimbook.json").exists());
    assert!(!dir.join("CLAIMBOOK.md").exists());

    let empty = write_source(&dir, "empty.mm", "// Empty claims.\n");
    for report_file in ["claimbook.json", "CLAIMBOOK.md"] {
        let out = dir.join(format!("blocked_{report_file}"));
        std::fs::create_dir(&out).unwrap();
        std::fs::create_dir(out.join(report_file)).unwrap();
        let output = claims(
            &dir,
            &empty,
            &["--require-complete", "--out-dir", out.to_str().unwrap()],
        );
        assert_eq!(output.status.code(), Some(5));
        assert!(String::from_utf8_lossy(&output.stderr).contains("Could not write"));
        assert!(!String::from_utf8_lossy(&output.stderr).contains("requires at least one claim"));
    }
}

#[test]
fn method_name_dependency_keeps_qualified_premise_name() {
    let dir = fresh_dir("method-name-premise");
    let source = copy_fixture(&dir, "claimbook_impl.mm", "impl.mm");
    let contents = std::fs::read_to_string(&source)
        .expect("read fixture")
        .replace("    atom get(", "    trusted atom get(");
    std::fs::write(
        &source,
        format!(
            "{contents}\natom caller() -> i64\n  requires: true;\n  ensures: result == 7;\n  body: 7;\n"
        ),
    )
    .expect("write method dependency source");
    let cert_path = certify(&dir, &source);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    cert.atoms
        .iter_mut()
        .find(|entry| entry.name == "caller")
        .expect("caller certificate")
        .dependencies = vec!["get".to_string()];
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize method dependency certificate"),
    )
    .expect("write method dependency certificate");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let output = claims(
        &dir,
        &source,
        &["--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        output.status.success(),
        "claims failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let caller = atom(&report, "caller");
    assert_eq!(caller["dependencies"], serde_json::json!(["Point::get"]));
    assert_eq!(
        caller["limiting_premises"],
        serde_json::json!([{
            "kind": "dependency",
            "name": "Point::get",
            "matched_from": "get",
            "grade": "G1"
        }])
    );
    assert_eq!(caller["effective_grade_complete"], false);
    let markdown =
        std::fs::read_to_string(out_dir.join("CLAIMBOOK.md")).expect("read Claim Book markdown");
    assert!(markdown.contains("dependency `Point::get` (matched from `get` by method name) (G1)"));

    let gate = claims(
        &dir,
        &source,
        &[
            "--require-grade",
            "G4",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(gate.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&gate.stderr)
        .contains("dependency `Point::get` (matched from `get` by method name) (G1)"));

    let complete_gate = claims(
        &dir,
        &source,
        &["--require-complete", "--out-dir", &out_dir_arg],
    );
    assert_eq!(complete_gate.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&complete_gate.stderr)
        .contains("caller: dependency coverage is incomplete; method-name resolution is not exact; resolved dependencies: Point::get"));
}

#[test]
fn complete_gate_distinguishes_ambiguous_and_exact_qualified_method_names() {
    let dir = fresh_dir("complete_ambiguous_methods");
    let method = include_str!("fixtures/claimbook_impl.mm");
    let source = write_source(
        &dir,
        "main.mm",
        &format!(
        "{method}\n{}\natom caller() -> i64\nrequires: true;\nensures: result == 7;\nbody: 7;\n",
        method.replace("Point", "Other")
    ),
    );
    let cert_path = certify(&dir, &source);
    let original: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).unwrap()).unwrap();
    for (dependency, exit) in [("get", 1), ("Point::get", 0)] {
        let mut cert = original.clone();
        cert.atoms
            .iter_mut()
            .find(|entry| entry.name == "caller")
            .unwrap()
            .dependencies = vec![dependency.to_string()];
        refresh_certificate_integrity(&mut cert);
        std::fs::write(&cert_path, serde_json::to_vec_pretty(&cert).unwrap()).unwrap();
        let output = claims(&dir, &source, &["--require-complete"]);
        assert_eq!(
            output.status.code(),
            Some(exit),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report = json_report(&dir.join("claimbook.json"));
        assert_eq!(
            atom(&report, "caller")["effective_grade_complete"],
            exit == 0
        );
        if exit == 1 {
            assert_eq!(
                atom(&report, "caller")["unresolved_dependencies"],
                json!(["get"])
            );
            assert!(
                String::from_utf8_lossy(&output.stderr).contains("unresolved dependencies: get")
            );
        }
    }
}

#[test]
fn lean_verified_evidence_requires_opt_in_and_current_audit() {
    let dir = fresh_dir("lean");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let cert_path = certify(&dir, &source);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    let atom_cert = cert
        .atoms
        .iter_mut()
        .find(|atom| atom.name == "verified_value")
        .expect("verified atom certificate");
    atom_cert.z3_check_result = status::Z3_LEAN_VERIFIED.to_string();
    atom_cert.translator_version = verification::LEAN_TRANSLATOR_VERSION.to_string();
    atom_cert.bridge_lemma_hash = verification::LEAN_BRIDGE_LEMMA_HASH.to_string();
    atom_cert.lean_result_metadata = Some(LeanResultMetadata {
        status: status::LEAN_STATUS_VERIFIED.to_string(),
        theorem_name: "verified_value_spec".to_string(),
        translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
        bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
        proof_path: "Generated/ClaimBook.lean".to_string(),
        diagnostics: vec![],
        kernel_axioms: Some(vec!["propext".to_string()]),
        axiom_audit: Some("passed".to_string()),
        ..Default::default()
    });
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize lean certificate"),
    )
    .expect("write lean certificate");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let without_opt_in = claims(
        &dir,
        &source,
        &["--format", "json", "--out-dir", &out_dir_arg],
    );
    assert!(without_opt_in.status.success());
    assert_eq!(
        atom(
            &json_report(&out_dir.join("claimbook.json")),
            "verified_value"
        )["grade"],
        "G0"
    );
    let with_opt_in = claims(
        &dir,
        &source,
        &[
            "--allow-lean-verified",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert!(with_opt_in.status.success());
    let report = json_report(&out_dir.join("claimbook.json"));
    let claim = atom(&report, "verified_value");
    assert_eq!(claim["grade"], "G4");
    assert_eq!(claim["evidence_kind"], "lean");
}

#[test]
fn z3_lean_dual_check_gates_g5_and_rejects_stale_metadata() {
    let dir = fresh_dir("lean_dual_check");
    let source = write_source(
        &dir,
        "main.mm",
        "atom verified_value(x: i64) -> i64 requires: true; ensures: result == x; body: x;",
    );
    let cert_path = certify(&dir, &source);
    let mut cert: ProofCertificate =
        serde_json::from_slice(&std::fs::read(&cert_path).expect("read generated certificate"))
            .expect("parse generated certificate");
    let atom_cert = cert
        .atoms
        .iter_mut()
        .find(|atom| atom.name == "verified_value")
        .expect("verified atom certificate");
    assert_eq!(atom_cert.z3_check_result, status::Z3_UNSAT);
    atom_cert.lean_dual_check = Some(LeanResultMetadata {
        status: status::LEAN_STATUS_VERIFIED.to_string(),
        theorem_name: "verified_value_dual".to_string(),
        translator_version: verification::LEAN_TRANSLATOR_VERSION.to_string(),
        bridge_lemma_hash: verification::LEAN_BRIDGE_LEMMA_HASH.to_string(),
        proof_path: "Generated/ClaimBookDual.lean".to_string(),
        kernel_axioms: Some(vec!["propext".to_string()]),
        axiom_audit: Some("passed".to_string()),
        ..Default::default()
    });
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize dual-check certificate"),
    )
    .expect("write dual-check certificate");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let without_opt_in = claims(
        &dir,
        &source,
        &[
            "--require-grade",
            "G5",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(without_opt_in.status.code(), Some(1));
    let report = json_report(&out_dir.join("claimbook.json"));
    let claim = atom(&report, "verified_value");
    assert_eq!(claim["grade"], "G4");
    assert!(claim["reason"]
        .as_str()
        .unwrap()
        .contains("--allow-lean-verified"));

    let with_opt_in = claims(
        &dir,
        &source,
        &[
            "--allow-lean-verified",
            "--require-grade",
            "G5",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(
        with_opt_in.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&with_opt_in.stdout),
        String::from_utf8_lossy(&with_opt_in.stderr)
    );
    let report = json_report(&out_dir.join("claimbook.json"));
    let claim = atom(&report, "verified_value");
    assert_eq!(claim["grade"], "G5");
    assert_eq!(claim["evidence_kind"], "z3+lean");

    let atom_cert = cert
        .atoms
        .iter_mut()
        .find(|atom| atom.name == "verified_value")
        .unwrap();
    atom_cert
        .lean_dual_check
        .as_mut()
        .unwrap()
        .translator_version = "stale-translator".to_string();
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        &cert_path,
        serde_json::to_vec_pretty(&cert).expect("serialize stale dual-check certificate"),
    )
    .expect("write stale dual-check certificate");
    let stale = claims(
        &dir,
        &source,
        &[
            "--allow-lean-verified",
            "--require-grade",
            "G5",
            "--format",
            "json",
            "--out-dir",
            &out_dir_arg,
        ],
    );
    assert_eq!(stale.status.code(), Some(1));
    let report = json_report(&out_dir.join("claimbook.json"));
    let claim = atom(&report, "verified_value");
    assert_eq!(claim["grade"], "G4");
    assert!(claim["reason"]
        .as_str()
        .unwrap()
        .contains("stale translator"));
}

#[test]
fn claims_with_import_does_not_persist_resolver_cache_or_create_unrequested_files() {
    let dir = fresh_dir("read_only_import");
    let source = dir.join("main.mm");
    std::fs::write(
        &source,
        r#"
import "dependency" as dependency;

atom main_value(x: i64) -> i64 {
    requires: true;
    ensures: result == x;
    body: x
}
"#,
    )
    .expect("write source with import");
    std::fs::write(
        dir.join("dependency.mm"),
        r#"
atom dependency_value(x: i64) -> i64 {
    requires: true;
    ensures: result == x;
    body: x
}
"#,
    )
    .expect("write imported fixture");
    certify(&dir, &source);

    let cache_path = dir.join(".mumei_cache");
    assert!(
        cache_path.exists(),
        "verify should exercise resolver caching"
    );
    std::fs::remove_file(&cache_path).expect("remove resolver cache before claims");

    let out_dir = dir.join("report");
    let out_dir_arg = out_dir.to_string_lossy().into_owned();
    let before = files_under(&dir);
    let first = claims(
        &dir,
        &source,
        &["--controls", "--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        first.status.success(),
        "claims failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    assert!(
        !cache_path.exists(),
        "claims must not recreate .mumei_cache"
    );

    let json_path = PathBuf::from("report/claimbook.json");
    let markdown_path = PathBuf::from("report/CLAIMBOOK.md");
    let expected_new_files = BTreeSet::from([json_path.clone(), markdown_path.clone()]);
    let created = files_under(&dir)
        .difference(&before)
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(created, expected_new_files);
    let first_json = std::fs::read(dir.join(&json_path)).expect("read first JSON report");
    let first_markdown =
        std::fs::read(dir.join(&markdown_path)).expect("read first Markdown report");

    let second = claims(
        &dir,
        &source,
        &["--controls", "--format", "both", "--out-dir", &out_dir_arg],
    );
    assert!(
        second.status.success(),
        "second claims run failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&second.stdout),
        String::from_utf8_lossy(&second.stderr)
    );
    assert_eq!(
        std::fs::read(dir.join(&json_path)).expect("read second JSON report"),
        first_json
    );
    assert_eq!(
        std::fs::read(dir.join(&markdown_path)).expect("read second Markdown report"),
        first_markdown
    );
    assert!(
        !cache_path.exists(),
        "claims must remain read-only on rerun"
    );
    assert_eq!(
        files_under(&dir)
            .difference(&before)
            .cloned()
            .collect::<BTreeSet<_>>(),
        expected_new_files
    );
}

#[test]
fn unparsable_certificate_and_input_return_exit_four() {
    let dir = fresh_dir("bad-cert");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let cert = dir.join("invalid.json");
    std::fs::write(&cert, "{").expect("write invalid certificate");
    let cert_arg = cert.to_string_lossy().into_owned();
    let output = claims(&dir, &source, &["--cert", &cert_arg]);
    assert_eq!(output.status.code(), Some(4));

    let invalid_source = dir.join("invalid.mm");
    std::fs::write(&invalid_source, "atom").expect("write invalid source");
    let output = claims(
        &dir,
        &invalid_source,
        &[
            "--format",
            "json",
            "--out-dir",
            dir.to_str().expect("UTF-8 path"),
        ],
    );
    assert_eq!(output.status.code(), Some(4));
}

/// Build a promotable acceptance triple inside `dir`: verify the clamp
/// fixture into a v1 record, declare a matching
/// `mumei.evidence-requirement-list/v1`, run `evidence accept
/// --requirement-list` and return (requirement_list, evidence, acceptance).
fn acceptance_triple(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    acceptance_triple_with_produced_at(dir, Some("2026-12-24T00:00:00Z"))
}

fn acceptance_triple_with_produced_at(
    dir: &Path,
    produced_at: Option<&str>,
) -> (PathBuf, PathBuf, PathBuf) {
    let source = copy_fixture(dir, "semantic_contract_clamp.mm", "ev.mm");
    let mut args = vec![
        "evidence",
        "verify-source",
        source.to_str().expect("UTF-8 path"),
        "--json",
    ];
    if let Some(produced_at) = produced_at {
        args.extend(["--produced-at", produced_at]);
    }
    let verify = run_in(dir, &args);
    assert!(verify.status.success());
    let record = dir.join("record.json");
    std::fs::write(&record, &verify.stdout).expect("write record");
    let saved: Value = serde_json::from_slice(&verify.stdout).expect("parse record");
    let requirement = json!({
        "schema_version": "mumei.evidence-requirement/v1",
        "subject_sha256": saved["subject"]["sha256"],
        "obligation_id": saved["obligation_id"],
        "semantics": {
            "profile": saved["semantics"]["profile"],
            "integer_model": saved["semantics"]["integer_model"],
            "target_triple": saved["semantics"]["target_triple"],
        },
        "minimum_assurance": "unbounded_proof",
        "correspondence_status": ["validated", "assumed"],
        "excluded_assumptions": [],
    });
    let requirement_list = dir.join("requirements.json");
    std::fs::write(
        &requirement_list,
        serde_json::to_vec_pretty(&json!({
            "schema_version": "mumei.evidence-requirement-list/v1",
            "requirements": [requirement],
        }))
        .expect("serialize requirement list"),
    )
    .expect("write requirement list");
    let accept = run_in(
        dir,
        &[
            "evidence",
            "accept",
            record.to_str().expect("UTF-8 path"),
            "--requirement-list",
            requirement_list.to_str().expect("UTF-8 path"),
            "--json",
        ],
    );
    assert!(
        accept.status.success(),
        "evidence accept failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&accept.stdout),
        String::from_utf8_lossy(&accept.stderr)
    );
    let acceptance = dir.join("acceptance.json");
    std::fs::write(&acceptance, &accept.stdout).expect("write acceptance");
    (requirement_list, record, acceptance)
}

#[test]
fn require_evidence_acceptance_gates_promotable_triple() {
    let dir = fresh_dir("acceptance-gate");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let (req, ev, acc) = (
        requirement_list.to_str().expect("UTF-8 path").to_string(),
        record.to_str().expect("UTF-8 path").to_string(),
        acceptance.to_str().expect("UTF-8 path").to_string(),
    );
    let args = ["--require-evidence-acceptance", &req, &ev, &acc];
    let output = claims(&dir, &source, &args);
    assert_eq!(
        output.status.code(),
        Some(0),
        "gate rejected a promotable triple\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    // A descriptor that does not pin the declared evidence fails closed.
    let tampered = dir.join("tampered.json");
    let mut record_doc: Value =
        serde_json::from_slice(&std::fs::read(&record).expect("read record"))
            .expect("parse record");
    record_doc["subject"]["sha256"] = json!("0".repeat(64));
    std::fs::write(
        &tampered,
        serde_json::to_vec_pretty(&record_doc).expect("reserialize"),
    )
    .expect("write tampered record");
    let tampered_arg = tampered.to_str().expect("UTF-8 path").to_string();
    let output = claims(
        &dir,
        &source,
        &["--require-evidence-acceptance", &req, &tampered_arg, &acc],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--require-evidence-acceptance"),
        "stderr:\n{stderr}"
    );
    assert!(!stderr.contains("clamp"), "stderr:\n{stderr}");

    // A non-accepted verdict fails closed too.
    let rejected_acceptance = dir.join("rejected-acceptance.json");
    let mut descriptor: Value =
        serde_json::from_slice(&std::fs::read(&acceptance).expect("read acceptance"))
            .expect("parse acceptance");
    descriptor["verdict"] = json!("inconclusive");
    std::fs::write(
        &rejected_acceptance,
        serde_json::to_vec_pretty(&descriptor).expect("reserialize"),
    )
    .expect("write rejected acceptance");
    let rejected_arg = rejected_acceptance
        .to_str()
        .expect("UTF-8 path")
        .to_string();
    let output = claims(
        &dir,
        &source,
        &["--require-evidence-acceptance", &req, &ev, &rejected_arg],
    );
    assert_eq!(output.status.code(), Some(1));

    // A missing input is a rejection, never a silent pass.
    let missing = dir
        .join("missing.json")
        .to_str()
        .expect("UTF-8 path")
        .to_string();
    let output = claims(
        &dir,
        &source,
        &["--require-evidence-acceptance", &req, &ev, &missing],
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn require_evidence_acceptance_gates_every_declared_triple() {
    let dir = fresh_dir("acceptance-gate-multi");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let (req, ev, acc) = (
        requirement_list.to_str().expect("UTF-8 path").to_string(),
        record.to_str().expect("UTF-8 path").to_string(),
        acceptance.to_str().expect("UTF-8 path").to_string(),
    );
    let missing = dir
        .join("missing.json")
        .to_str()
        .expect("UTF-8 path")
        .to_string();

    // A passing first triple must not mask a rejecting second triple.
    let output = claims(
        &dir,
        &source,
        &[
            "--require-evidence-acceptance",
            &req,
            &ev,
            &acc,
            "--require-evidence-acceptance",
            &req,
            &ev,
            &missing,
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--require-evidence-acceptance"),
        "stderr:\n{stderr}"
    );

    // Two promotable triples pass.
    let output = claims(
        &dir,
        &source,
        &[
            "--require-evidence-acceptance",
            &req,
            &ev,
            &acc,
            "--require-evidence-acceptance",
            &req,
            &ev,
            &acc,
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "gate rejected two promotable triples\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[derive(Clone)]
struct TrustFixtureSpec {
    wrong_signing_key: bool,
    revoke_key: bool,
    envelope_produced_at: Option<String>,
    policy_tool_name: Option<String>,
    revocation_version: u64,
}

impl Default for TrustFixtureSpec {
    fn default() -> Self {
        Self {
            wrong_signing_key: false,
            revoke_key: false,
            envelope_produced_at: None,
            policy_tool_name: None,
            revocation_version: 2,
        }
    }
}

fn write_consumer_trust_fixture(dir: &Path, record: &Path, spec: &TrustFixtureSpec) -> PathBuf {
    use mumei_core::producer_signature::{decode_secret_key, sign};

    // Obviously fake sentinel key material (AGENTS.md: never a real-looking secret).
    const PRODUCER_SECRET: &str =
        "1111111111111111111111111111111111111111111111111111111111111111";
    const WRONG_PRODUCER_SECRET: &str =
        "3333333333333333333333333333333333333333333333333333333333333333";
    const ROOT_SECRET: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const REVOCATION_ROOT_SECRET: &str =
        "4444444444444444444444444444444444444444444444444444444444444444";

    let record_bytes = std::fs::read(record).expect("read evidence record");
    let record_json: Value = serde_json::from_slice(&record_bytes).expect("parse evidence record");
    let producer_key = decode_secret_key(PRODUCER_SECRET).expect("decode producer key");
    let producer_public = hex::encode(producer_key.verifying_key().as_bytes());
    let signing_secret = if spec.wrong_signing_key {
        WRONG_PRODUCER_SECRET
    } else {
        PRODUCER_SECRET
    };
    let signing_key = decode_secret_key(signing_secret).expect("decode signing key");
    let produced_at = spec
        .envelope_produced_at
        .as_deref()
        .unwrap_or("2026-12-24T00:00:00Z");
    let envelope = serde_json::to_value(
        sign(&record_bytes, &signing_key, "producer-a", Some(produced_at)).expect("sign evidence"),
    )
    .expect("serialize envelope");
    let envelope_bytes = serde_json::to_vec_pretty(&envelope).expect("encode envelope");

    let root_key = decode_secret_key(ROOT_SECRET).expect("decode root key");
    let root_public = hex::encode(root_key.verifying_key().as_bytes());
    let registry_bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": "mumei.producer-key-registry/v1",
        "registry": {
            "producer-a": {
                "principal": "producer-principal",
                "not_before": "2026-01-01T00:00:00Z",
                "not_after": "2027-01-01T00:00:00Z"
            }
        }
    }))
    .expect("encode registry");
    let registry_signature = serde_json::to_value(
        sign(&registry_bytes, &root_key, "root", None).expect("sign registry"),
    )
    .expect("serialize registry signature");
    let registry_signature_bytes =
        serde_json::to_vec_pretty(&registry_signature).expect("encode registry signature");

    let revoked_keys = if spec.revoke_key {
        json!(["producer-a"])
    } else {
        json!([])
    };
    let revocation_bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": "mumei.key-revocation-list/v2",
        "list_version": spec.revocation_version,
        "issued_at": "2026-12-23T00:00:00Z",
        "not_after": "2026-12-25T00:00:00Z",
        "revoked_keys": revoked_keys
    }))
    .expect("encode revocation list");
    let revocation_root_key =
        decode_secret_key(REVOCATION_ROOT_SECRET).expect("decode revocation root key");
    let revocation_root_public = hex::encode(revocation_root_key.verifying_key().as_bytes());
    let revocation_signature = serde_json::to_value(
        sign(&revocation_bytes, &revocation_root_key, "root", None).expect("sign revocation list"),
    )
    .expect("serialize revocation signature");
    let revocation_signature_bytes =
        serde_json::to_vec_pretty(&revocation_signature).expect("encode revocation signature");

    let provenance = &record_json["provenance"];
    let adapter = &provenance["adapter"];
    let tool = &provenance["tool"];
    let tool_name = spec
        .policy_tool_name
        .clone()
        .unwrap_or_else(|| tool["name"].as_str().expect("tool name string").to_owned());
    let policy_bytes = serde_json::to_vec_pretty(&json!({
        "schema_version": "mumei.evidence-consumer-trust-policy/v1",
        "producer_key_id": "producer-a",
        "producer_public_key": producer_public,
        "registry_root_public_key": root_public,
        "revocation_root_public_key": revocation_root_public,
        "max_age_seconds": 7200,
        "min_revocation_list_version": 2,
        "required_provenance": {
            "adapter_id": adapter["id"],
            "adapter_version": adapter["version"],
            "adapter_protocol_version": adapter["protocol_version"],
            "tool_name": tool_name,
            "tool_version": tool["version"],
            "configuration_fingerprint": provenance["configuration_fingerprint"]
        }
    }))
    .expect("encode policy");

    let trust_dir = dir.join("trust");
    std::fs::create_dir_all(&trust_dir).expect("create trust directory");
    let files = [
        ("policy.json", &policy_bytes),
        ("evidence.sig.json", &envelope_bytes),
        ("registry.json", &registry_bytes),
        ("registry.sig.json", &registry_signature_bytes),
        ("revocation.json", &revocation_bytes),
        ("revocation.sig.json", &revocation_signature_bytes),
    ];
    for (name, bytes) in files {
        std::fs::write(trust_dir.join(name), bytes).expect("write trust artifact");
    }
    let pin = |path: &str, bytes: &[u8]| {
        json!({
            "path": path,
            "sha256": mumei_core::native_bundle::sha256(bytes)
        })
    };
    let manifest = json!({
        "schema_version": "mumei.evidence-consumer-trust-inputs/v1",
        "consumer_trust_policy": pin("trust/policy.json", &policy_bytes),
        "producer_signature": pin("trust/evidence.sig.json", &envelope_bytes),
        "key_registry": pin("trust/registry.json", &registry_bytes),
        "registry_signature": pin("trust/registry.sig.json", &registry_signature_bytes),
        "revocation_list": pin("trust/revocation.json", &revocation_bytes),
        "revocation_signature": pin("trust/revocation.sig.json", &revocation_signature_bytes)
    });
    let manifest_path = dir.join("consumer-trust-inputs.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).expect("encode trust inputs"),
    )
    .expect("write trust inputs");
    manifest_path
}

fn claims_with_consumer_trust_paths(
    dir: &Path,
    source: &Path,
    requirement_list: &Path,
    record: &Path,
    acceptance: &Path,
    manifest: &Path,
    reference_time: &str,
) -> Output {
    claims(
        dir,
        source,
        &[
            "--require-evidence-acceptance",
            requirement_list.to_str().expect("UTF-8 path"),
            record.to_str().expect("UTF-8 path"),
            acceptance.to_str().expect("UTF-8 path"),
            "--require-evidence-consumer-trust-inputs",
            manifest.to_str().expect("UTF-8 path"),
            "--reference-time",
            reference_time,
        ],
    )
}

fn run_claims_with_consumer_trust(spec: TrustFixtureSpec, reference_time: &str) -> Output {
    let dir = fresh_dir("consumer-trust");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &spec);
    claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        reference_time,
    )
}

#[test]
fn require_evidence_consumer_trust_inputs_accepts_signed_single_evidence() {
    let output =
        run_claims_with_consumer_trust(TrustFixtureSpec::default(), "2026-12-24T01:00:00Z");
    assert_eq!(
        output.status.code(),
        Some(0),
        "consumer trust gate rejected a valid signed input\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn require_evidence_consumer_trust_inputs_accepts_every_corresponding_triple() {
    let dir = fresh_dir("consumer-trust-multi");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let (req, ev, acc, trust) = (
        requirement_list.to_str().expect("UTF-8 path"),
        record.to_str().expect("UTF-8 path"),
        acceptance.to_str().expect("UTF-8 path"),
        manifest.to_str().expect("UTF-8 path"),
    );
    let relative_trust = "consumer-trust-inputs.json";
    let output = claims(
        &dir,
        &source,
        &[
            "--require-evidence-acceptance",
            req,
            ev,
            acc,
            "--require-evidence-acceptance",
            req,
            ev,
            acc,
            "--require-evidence-consumer-trust-inputs",
            trust,
            "--require-evidence-consumer-trust-inputs",
            relative_trust,
            "--reference-time",
            "2026-12-24T01:00:00Z",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "consumer trust gate rejected two corresponding triples\nstderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn require_evidence_consumer_trust_inputs_do_not_echo_input_bytes() {
    let sentinel = "UNTRUSTED_INPUT_SENTINEL";
    let dir = fresh_dir("consumer-trust-no-echo");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let policy_path = dir.join("trust/policy.json");
    let mut policy: Value =
        serde_json::from_slice(&std::fs::read(&policy_path).expect("read policy"))
            .expect("parse policy");
    policy["schema_version"] = json!(sentinel);
    let policy_bytes = serde_json::to_vec_pretty(&policy).expect("encode invalid policy");
    std::fs::write(&policy_path, &policy_bytes).expect("write invalid policy");
    let mut inputs: Value =
        serde_json::from_slice(&std::fs::read(&manifest).expect("read trust inputs"))
            .expect("parse trust inputs");
    inputs["consumer_trust_policy"]["sha256"] =
        json!(mumei_core::native_bundle::sha256(&policy_bytes));
    std::fs::write(
        &manifest,
        serde_json::to_vec_pretty(&inputs).expect("encode trust inputs"),
    )
    .expect("write trust inputs");
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("invalid consumer trust policy"),
        "stderr:\n{stderr}"
    );
    assert!(!stderr.contains(sentinel), "stderr:\n{stderr}");
}

#[test]
fn require_evidence_consumer_trust_inputs_rejects_digest_mismatch() {
    let dir = fresh_dir("consumer-trust-digest");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let envelope = dir.join("trust/evidence.sig.json");
    let mut bytes = std::fs::read(&envelope).expect("read signature envelope");
    bytes.push(b'\n');
    std::fs::write(&envelope, bytes).expect("tamper signature envelope");
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("digest mismatch"), "stderr:\n{stderr}");
}

#[cfg(unix)]
#[test]
fn require_evidence_consumer_trust_inputs_rejects_symlinked_artifacts() {
    let dir = fresh_dir("consumer-trust-symlink");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let policy = dir.join("trust/policy.json");
    let target = dir.join("trust/policy-target.json");
    std::fs::rename(&policy, &target).expect("move policy target");
    std::os::unix::fs::symlink(&target, &policy).expect("create policy symlink");
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("could not read pinned input"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn require_evidence_consumer_trust_inputs_rejects_failed_trust_dimensions() {
    let wrong_key = TrustFixtureSpec {
        wrong_signing_key: true,
        ..Default::default()
    };
    let revoked = TrustFixtureSpec {
        revoke_key: true,
        ..Default::default()
    };
    let wrong_provenance = TrustFixtureSpec {
        policy_tool_name: Some("wrong-tool".to_owned()),
        ..Default::default()
    };
    let mismatched_time = TrustFixtureSpec {
        envelope_produced_at: Some("2026-12-24T00:00:01Z".to_owned()),
        ..Default::default()
    };
    let old_revocation = TrustFixtureSpec {
        revocation_version: 1,
        ..Default::default()
    };

    for (spec, expected) in [
        (wrong_key, "signature_valid"),
        (revoked, "key_not_revoked"),
        (wrong_provenance, "required_provenance"),
        (mismatched_time, "produced_at_signed"),
        (old_revocation, "revocation_list_current"),
    ] {
        let output = run_claims_with_consumer_trust(spec, "2026-12-24T01:00:00Z");
        assert_eq!(output.status.code(), Some(1), "{expected}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("--require-evidence-consumer-trust-inputs"),
            "{expected}\nstderr:\n{stderr}"
        );
        assert!(stderr.contains(expected), "stderr:\n{stderr}");
    }

    let stale = run_claims_with_consumer_trust(TrustFixtureSpec::default(), "2026-12-24T03:00:01Z");
    assert_eq!(stale.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&stale.stderr);
    assert!(stderr.contains("envelope_fresh"), "stderr:\n{stderr}");
}

#[test]
fn require_evidence_consumer_trust_inputs_rejects_future_envelope_time() {
    let dir = fresh_dir("consumer-trust-future");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) =
        acceptance_triple_with_produced_at(&dir, Some("2026-12-24T02:00:00Z"));
    let manifest = write_consumer_trust_fixture(
        &dir,
        &record,
        &TrustFixtureSpec {
            envelope_produced_at: Some("2026-12-24T02:00:00Z".to_owned()),
            ..Default::default()
        },
    );
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("envelope_fresh"), "stderr:\n{stderr}");
}

#[test]
fn consumer_trust_pass_cannot_rescue_descriptor_mismatch() {
    let dir = fresh_dir("consumer-trust-descriptor-mismatch");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let mut descriptor: Value =
        serde_json::from_slice(&std::fs::read(&acceptance).expect("read acceptance"))
            .expect("parse acceptance");
    descriptor["evidence_fingerprint"] = json!("0".repeat(64));
    std::fs::write(
        &acceptance,
        serde_json::to_vec_pretty(&descriptor).expect("encode acceptance"),
    )
    .expect("write mismatched acceptance");
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--require-evidence-acceptance"),
        "stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("consumer trust verification failed"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn require_evidence_consumer_trust_inputs_rejects_missing_record_produced_at() {
    let dir = fresh_dir("consumer-trust-missing-time");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple_with_produced_at(&dir, None);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "2026-12-24T01:00:00Z",
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("produced_at_signed"), "stderr:\n{stderr}");
}

#[test]
fn require_evidence_consumer_trust_inputs_rejects_evidence_lists() {
    let dir = fresh_dir("consumer-trust-list");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let record_json: Value =
        serde_json::from_slice(&std::fs::read(&record).expect("read evidence record"))
            .expect("parse evidence record");
    let list = dir.join("evidence-list.json");
    std::fs::write(
        &list,
        serde_json::to_vec_pretty(&json!({
            "schema_version": "mumei.verification-evidence-list/v1",
            "evidence": [record_json]
        }))
        .expect("encode evidence list"),
    )
    .expect("write evidence list");
    let output = claims(
        &dir,
        &source,
        &[
            "--require-evidence-acceptance",
            requirement_list.to_str().expect("UTF-8 path"),
            list.to_str().expect("UTF-8 path"),
            acceptance.to_str().expect("UTF-8 path"),
            "--require-evidence-consumer-trust-inputs",
            manifest.to_str().expect("UTF-8 path"),
            "--reference-time",
            "2026-12-24T01:00:00Z",
        ],
    );
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("evidence is not one closed v1 record"),
        "stderr:\n{stderr}"
    );
}

#[test]
fn consumer_trust_inputs_require_matching_triples_and_reference_time() {
    let dir = fresh_dir("consumer-trust-usage");
    let source = copy_fixture(&dir, "claimbook_atoms.mm", "main.mm");
    let missing = dir.join("missing.json");
    let missing = missing.to_str().expect("UTF-8 path");
    let output = claims(
        &dir,
        &source,
        &[
            "--require-evidence-consumer-trust-inputs",
            missing,
            "--reference-time",
            "2026-12-24T01:00:00Z",
        ],
    );
    assert_eq!(output.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("once per --require-evidence-acceptance triple"),
        "stderr:\n{stderr}"
    );

    let output = claims(
        &dir,
        &source,
        &["--require-evidence-consumer-trust-inputs", missing],
    );
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--reference-time"), "stderr:\n{stderr}");

    let output = claims(&dir, &source, &["--reference-time", "2026-12-24T01:00:00Z"]);
    assert_eq!(output.status.code(), Some(2));

    let (requirement_list, record, acceptance) = acceptance_triple(&dir);
    let manifest = write_consumer_trust_fixture(&dir, &record, &TrustFixtureSpec::default());
    let output = claims_with_consumer_trust_paths(
        &dir,
        &source,
        &requirement_list,
        &record,
        &acceptance,
        &manifest,
        "not-a-time",
    );
    assert_eq!(output.status.code(), Some(4));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--reference-time must be an RFC 3339 timestamp"),
        "stderr:\n{stderr}"
    );
}
