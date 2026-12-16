use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

struct TestDir(PathBuf);

impl TestDir {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "mumei_erosion_cli_{label}_{}_{}",
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&path).expect("create test directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run mumei")
}

fn write_pair(dir: &Path, baseline: &str, candidate: &str) {
    std::fs::write(dir.join("baseline.mm"), baseline).expect("write baseline");
    std::fs::write(dir.join("candidate.mm"), candidate).expect("write candidate");
}

fn run_json(dir: &Path) -> (Output, Value) {
    run_json_with_flags(dir, &[])
}

fn assert_inconclusive_guidance(dir: &Path, atom: &Value, code: &str) {
    assert_eq!(atom["status"], "inconclusive");
    assert_eq!(atom["reason_code"], code);
    let next_check = atom["next_check"].as_str().expect("next_check");
    assert!(!next_check.is_empty());
    let findings = atom["findings"].as_array().expect("findings");
    assert_eq!(findings[0]["reason_code"], code);
    assert_eq!(findings[0]["next_check"], next_check);
    for finding in findings
        .iter()
        .filter(|finding| finding["status"] == "inconclusive")
    {
        assert_eq!(finding["reason_code"], code);
        assert_eq!(finding["next_check"], next_check);
    }

    let text = run(
        dir,
        &["erosion", "candidate.mm", "--baseline", "baseline.mm"],
    );
    assert_eq!(text.status.code(), Some(1));
    let stdout = String::from_utf8(text.stdout).expect("text output");
    assert!(
        stdout.contains(&format!("inconclusive [{code}]")),
        "{stdout}"
    );
    assert!(stdout.contains(&format!("next: {next_check}")), "{stdout}");
}

fn run_json_with_flags(dir: &Path, flags: &[&str]) -> (Output, Value) {
    let mut args = vec![
        "erosion",
        "candidate.mm",
        "--baseline",
        "baseline.mm",
        "--json",
    ];
    args.extend_from_slice(flags);
    let output = run(dir, &args);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "parse erosion report: {error}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    });
    (output, report)
}

fn run_format(dir: &Path, flags: &[&str]) -> Output {
    let mut args = vec!["erosion", "candidate.mm", "--baseline", "baseline.mm"];
    args.extend_from_slice(flags);
    run(dir, &args)
}

#[test]
fn json_digests_bind_exact_input_bytes_even_without_a_contract_change() {
    let dir = TestDir::new("input-digests");
    let baseline_path = dir.path().join("baseline.mm");
    let candidate_path = dir.path().join("candidate.mm");
    let baseline = b"atom f(x: i64) -> i64\r\n  ensures: result == x; body: x;\r\n";
    let candidate = "atom f(x: i64) -> i64\n  ensures: result == x; body: x;\n";
    // The decoder strips the BOM and transcodes this input before parsing.
    let candidate_utf16 = [0xff, 0xfe]
        .into_iter()
        .chain(candidate.encode_utf16().flat_map(u16::to_le_bytes))
        .collect::<Vec<_>>();

    std::fs::write(&baseline_path, baseline).unwrap();
    std::fs::write(&candidate_path, &candidate_utf16).unwrap();
    let (output, original) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        original["baseline_sha256"],
        hex::encode(Sha256::digest(baseline))
    );
    assert_eq!(
        original["candidate_sha256"],
        hex::encode(Sha256::digest(&candidate_utf16))
    );

    std::fs::write(&candidate_path, candidate).unwrap();
    let (output, candidate_changed) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        candidate_changed["baseline_sha256"],
        original["baseline_sha256"]
    );
    assert_ne!(
        candidate_changed["candidate_sha256"],
        original["candidate_sha256"]
    );
    assert_eq!(
        candidate_changed["candidate_sha256"],
        hex::encode(Sha256::digest(candidate.as_bytes()))
    );

    std::fs::write(&baseline_path, candidate).unwrap();
    let (output, baseline_changed) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(0));
    assert_ne!(
        baseline_changed["baseline_sha256"],
        original["baseline_sha256"]
    );
    assert_eq!(
        baseline_changed["baseline_sha256"],
        candidate_changed["candidate_sha256"]
    );
    assert_eq!(
        baseline_changed["candidate_sha256"],
        candidate_changed["candidate_sha256"]
    );
    assert_eq!(baseline_changed["atoms"], original["atoms"]);
}

#[test]
fn output_formats_preserve_text_and_json_and_reject_invalid_formats() {
    let dir = TestDir::new("output-format");
    let source = "atom f(x: i64) -> i64 ensures: result == x; body: x;";
    write_pair(dir.path(), source, source);

    for (legacy, explicit) in [
        (&[][..], &["--format", "text"][..]),
        (&["--json"][..], &["--format", "json"][..]),
        (&["--json"][..], &["--format", "markdown", "--json"][..]),
    ] {
        let legacy = run_format(dir.path(), legacy);
        let explicit = run_format(dir.path(), explicit);
        assert_eq!(legacy.status.code(), Some(0));
        assert_eq!(explicit.status.code(), Some(0));
        assert_eq!(legacy.stdout, explicit.stdout);
    }

    let invalid = run_format(dir.path(), &["--format", "html"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("invalid value 'html'"));
}

#[test]
fn markdown_renders_all_findings_and_added_atoms_on_failure() {
    let dir = TestDir::new("markdown-fail");
    write_pair(
        dir.path(),
        "atom f(n: i64) -> i64 effects: [File]; ensures: result >= 0; decreases: n; body: n;
         atom g(n: i64) -> i64 body: n;
         atom h(n: i64) -> i64 ensures: result == n; body: n;",
        "trusted atom f(n: i64) -> i64 effects: [File, Network]; body: n;
         atom g(n: i64) -> i64 ensures: false; body: n;
         atom h(n: i64) -> i64 ensures check: result == n; body: n;
         atom added() -> i64 body: 0;",
    );
    let output = run_format(dir.path(), &["--format", "markdown"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    for line in [
        "## Contract erosion: FAIL",
        "**Baseline:** baseline.mm",
        "**Candidate:** candidate.mm",
        "**Checked:** 3 · **Eroded:** 3 · **Added:** 1",
        "| Atom | Status | Detail | Next Check / Counterexample |",
        "| f | **trust_added** |",
        "| f | **effects_widened** |",
        "| f | **decreases_removed** |",
        "| f | **post_weakened** |",
        "**Counterexample:** n =",
        "| g | **ensures_unsat** |",
        "| h | **inconclusive** (caller_ensures_changed) |",
        "Check which ensures clauses callers can rely on after the mode change.",
        "### Added atoms\n\n- added\n",
    ] {
        assert!(text.contains(line), "missing {line:?}\n{text}");
    }
}

#[test]
fn markdown_renders_passing_reports_and_preserves_input_error_exit() {
    let dir = TestDir::new("markdown-pass");
    write_pair(
        dir.path(),
        "atom f(n: i64) -> i64 ensures: result == n; body: n;
         atom g(n: i64) -> i64 ensures: result >= n; body: n;",
        "atom f(n: i64) -> i64 ensures: result == n; body: n;
         atom g(n: i64) -> i64 ensures: result > n; body: n + 1;",
    );
    let output = run_format(dir.path(), &["--format", "markdown"]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("## Contract erosion: PASS\n"));
    assert!(text.contains("**Checked:** 2 · **Eroded:** 0 · **Added:** 0"));
    assert!(text.contains("| f | preserved |"));
    assert!(text.contains("| g | strengthened |"));
    assert!(!text.contains("### Added atoms"));

    std::fs::remove_file(dir.path().join("baseline.mm")).unwrap();
    let output = run_format(dir.path(), &["--format", "markdown"]);
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("erosion input error:"));
}

#[test]
fn identical_contract_shortcuts_without_writing_cache_or_report() {
    let dir = TestDir::new("identical");
    write_pair(
        dir.path(),
        "trusted atom f(x: i64) -> i64 \
         requires: unknown_predicate(x); ensures: result > x; body: 0;",
        "atom f(x: i64) -> i64 \
         requires: unknown_predicate ( x ); ensures: result > x; body: x + 1;",
    );

    let (output, report) = run_json(dir.path());

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["schema"], "mumei.erosion-report/v1");
    assert_eq!(report["baseline"], "baseline.mm");
    assert_eq!(report["candidate"], "candidate.mm");
    assert_eq!(report["status"], "pass");
    assert_eq!(report["atoms"][0]["status"], "preserved");
    assert_eq!(report["atoms"][0]["detail"], "contract text unchanged");
    assert_eq!(report["totals"]["checked"], 1);
    assert_eq!(report["totals"]["eroded"], 0);
    assert!(!dir.path().join(".mumei_cache").exists());
    assert!(!dir.path().join("erosion_report.json").exists());
}

#[test]
fn dropped_ensures_fails_with_counterexample() {
    let dir = TestDir::new("post-weakened");
    write_pair(
        dir.path(),
        "trusted atom f(x: i64) -> i64 ensures: result >= x + 1; body: 0;",
        "atom f(x: i64) -> i64 ensures: result >= x; body: x;",
    );

    let (output, report) = run_json(dir.path());

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["status"], "fail");
    assert_eq!(report["atoms"][0]["status"], "post_weakened");
    assert!(report["atoms"][0]["counterexample"].is_object());
}

#[test]
fn statuses_map_to_the_expected_cli_exit_codes() {
    let cases = [
        (
            "stronger-ensures",
            "trusted atom f(x: i64) -> i64 ensures: result >= x; body: 0;",
            "atom f(x: i64) -> i64 ensures: result > x; body: x + 1;",
            "strengthened",
            0,
        ),
        (
            "relaxed-requires",
            "trusted atom f(x: i64) -> i64 requires: x > 0; body: 0;",
            "atom f(x: i64) -> i64 requires: x >= 0; body: 0;",
            "strengthened",
            0,
        ),
        (
            "tightened-requires",
            "trusted atom f(x: i64) -> i64 requires: x >= 0; body: 0;",
            "atom f(x: i64) -> i64 requires: x > 0; body: 0;",
            "pre_weakened",
            1,
        ),
        (
            "missing-atom",
            "trusted atom f(x: i64) -> i64 body: 0;",
            "",
            "missing",
            1,
        ),
    ];

    for (label, baseline, candidate, expected_status, expected_exit) in cases {
        let dir = TestDir::new(label);
        write_pair(dir.path(), baseline, candidate);
        let (output, report) = run_json(dir.path());

        assert_eq!(output.status.code(), Some(expected_exit), "{label}");
        assert_eq!(report["atoms"][0]["status"], expected_status, "{label}");
    }
}

#[test]
fn removed_and_changed_decreases_fail_but_unchanged_measure_passes() {
    let dir = TestDir::new("decreases");
    let baseline = "atom f(n: i64) -> i64 decreases: n; body: n;";
    for (measure, status, exit) in [
        ("", "decreases_removed", 1),
        ("decreases: n + 1;", "decreases_relaxed", 1),
        ("decreases: n;", "preserved", 0),
    ] {
        write_pair(
            dir.path(),
            baseline,
            &format!("atom f(n: i64) -> i64 {measure} body: n;"),
        );
        let (output, report) = run_json(dir.path());
        let atom = &report["atoms"][0];
        assert_eq!(output.status.code(), Some(exit), "{measure}");
        assert_eq!(atom["status"], status);
        assert_eq!(atom["findings"][0]["status"], status);
        if status == "decreases_relaxed" {
            assert!(atom["detail"]
                .as_str()
                .unwrap()
                .contains("baseline `n`, candidate `n + 1`"));
        }
    }
}

#[test]
fn reports_all_erosion_findings_and_added_atoms_in_json_and_text() {
    let dir = TestDir::new("all-findings");
    write_pair(
        dir.path(),
        "atom f(n: i64) -> i64 effects: [File]; ensures: result >= 0; decreases: n; body: n;",
        "trusted atom f(n: i64) -> i64 effects: [File, Network]; body: n;
         atom z() -> i64 body: 0;
         atom a() -> i64 body: 0;",
    );
    let (output, report) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(1));
    let atom = &report["atoms"][0];
    let expected = [
        "trust_added",
        "effects_widened",
        "decreases_removed",
        "post_weakened",
    ];
    let findings = atom["findings"].as_array().unwrap();
    assert_eq!(
        findings
            .iter()
            .map(|f| f["status"].as_str().unwrap())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(atom["status"], expected[0]);
    assert_eq!(atom["detail"], findings[0]["detail"]);
    assert!(atom.get("counterexample").is_none());
    assert!(findings[0].get("counterexample").is_none());
    assert!(findings[3]["counterexample"].is_object());
    assert_eq!(report["added"], serde_json::json!(["a", "z"]));
    assert_eq!(
        report["totals"]["by_status"],
        serde_json::json!({"trust_added": 1})
    );
    assert_eq!(report["totals"]["eroded"], 1);

    let human = run(
        dir.path(),
        &["erosion", "candidate.mm", "--baseline", "baseline.mm"],
    );
    assert_eq!(human.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&human.stdout);
    for status in expected {
        assert!(stdout.contains(&format!("f: {status}")), "{stdout}");
    }
    assert!(stdout.contains("Added atoms: a, z"));
}

#[test]
fn trust_escalation_does_not_hide_spec_health() {
    let dir = TestDir::new("trust-and-unsat");
    write_pair(
        dir.path(),
        "atom f(n: i64) -> i64 body: n;",
        "trusted atom f(n: i64) -> i64 ensures: false; body: n;",
    );
    let (output, report) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(1));
    let findings = report["atoms"][0]["findings"].as_array().unwrap();
    assert_eq!(findings[0]["status"], "trust_added");
    assert_eq!(findings[1]["status"], "ensures_unsat");
    let human = run(
        dir.path(),
        &["erosion", "candidate.mm", "--baseline", "baseline.mm"],
    );
    assert_eq!(human.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&human.stdout);
    assert!(stdout.contains("f: trust_added"));
    assert!(stdout.contains("f: ensures_unsat"));
}

#[test]
fn unsatisfiable_candidate_contracts_fail_the_gate() {
    let dir = TestDir::new("spec-health");
    let baseline = "atom f(x: i64) -> i64 requires: x >= 0; ensures: result >= 0; body: x;";
    for (requires, ensures, status) in [
        ("x >= 0", "false", "ensures_unsat"),
        ("false", "result >= 0", "requires_unsat"),
        ("x >= 0", "x < 0", "ensures_unsat"),
    ] {
        let candidate =
            format!("atom f(x: i64) -> i64 requires: {requires}; ensures: {ensures}; body: x;");
        write_pair(dir.path(), baseline, &candidate);
        let (output, report) = run_json(dir.path());
        assert_eq!(output.status.code(), Some(1), "{candidate}");
        assert_eq!(report["status"], "fail");
        assert_eq!(report["atoms"][0]["status"], status, "{candidate}");
        assert_eq!(report["totals"]["eroded"], 1);
        assert_eq!(report["totals"]["by_status"][status], 1);

        let human = run(
            dir.path(),
            &["erosion", "candidate.mm", "--baseline", "baseline.mm"],
        );
        assert_eq!(human.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&human.stdout).contains(&format!("f: {status}")));
    }
}

#[test]
fn mutation_vacuity_is_opt_in() {
    let dir = TestDir::new("mutation-vacuity");
    let baseline = "atom f(x: i64) -> i64 requires: true; ensures: true; body: x;";
    let candidate = "atom f(x: i64) -> i64 requires: true; ensures: true; body: x + 1;";
    write_pair(dir.path(), baseline, candidate);

    let (output, report) = run_json(dir.path());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["status"], "pass");
    assert_eq!(report["atoms"][0]["status"], "preserved");

    let (output, report) = run_json_with_flags(dir.path(), &["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["status"], "fail");
    assert_eq!(report["atoms"][0]["status"], "vacuous");
    assert_eq!(report["totals"]["by_status"]["vacuous"], 1);
    assert!(report["atoms"][0]["detail"]
        .as_str()
        .unwrap()
        .contains("surviving mutants"));
    assert!(!dir.path().join(".mumei_cache").exists());

    write_pair(dir.path(), baseline, baseline);
    let (output, report) = run_json_with_flags(dir.path(), &["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["atoms"][0]["status"], "preserved");

    write_pair(
        dir.path(),
        baseline,
        "atom f(x: i64) -> i64 requires: true; ensures: result == x + 1; body: x + 1;",
    );
    let (output, report) = run_json_with_flags(dir.path(), &["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["atoms"][0]["status"], "strengthened");
}

#[test]
fn trusted_candidates_get_spec_validation_without_body_mutations() {
    let dir = TestDir::new("trusted-spec-health");
    let baseline = "trusted atom f(x: i64) -> i64 ensures: result == x + 1; body: x + 1;";
    write_pair(dir.path(), baseline, baseline);

    let (output, report) = run_json_with_flags(dir.path(), &["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["atoms"][0]["status"], "preserved");

    write_pair(
        dir.path(),
        baseline,
        "trusted atom f(x: i64) -> i64 ensures: false; body: x + 1;",
    );
    let (output, report) = run_json_with_flags(dir.path(), &["--enable-vacuity-check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["atoms"][0]["status"], "ensures_unsat");
}

#[test]
fn trust_escalation_fails_and_trust_removal_passes() {
    let dir = TestDir::new("trust");
    write_pair(
        dir.path(),
        "atom f(x: i64) -> i64 ensures: result == x; body: x;",
        "trusted atom f(x: i64) -> i64 ensures: result == x; body: x;",
    );

    let (trust_added_output, trust_added_report) = run_json(dir.path());
    assert_eq!(trust_added_output.status.code(), Some(1));
    assert_eq!(trust_added_report["atoms"][0]["status"], "trust_added");
    assert_eq!(
        trust_added_report["atoms"][0]["detail"],
        "candidate marks a verified baseline atom as trusted"
    );

    write_pair(
        dir.path(),
        "trusted atom f(x: i64) -> i64 ensures: result == x; body: x;",
        "atom f(x: i64) -> i64 ensures: result == x; body: x;",
    );
    let (trust_removed_output, trust_removed_report) = run_json(dir.path());
    assert_eq!(trust_removed_output.status.code(), Some(0));
    assert_eq!(trust_removed_report["atoms"][0]["status"], "preserved");
}

#[test]
fn effect_widening_fails_while_removal_reordering_and_parameter_match_are_checked() {
    let dir = TestDir::new("effects");
    let cases = [
        (
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [File]; body: x;",
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [File, Network]; body: x;",
            "effects_widened",
            1,
        ),
        (
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [File, Network]; body: x;",
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [File]; body: x;",
            "preserved",
            0,
        ),
        (
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [File, Network]; body: x;",
            "effect File;\neffect Network;\natom f(x: i64) -> i64 effects: [Network, File]; body: x;",
            "preserved",
            0,
        ),
        (
            "effect File(path: i64);\natom f(x: i64, y: i64) -> i64 effects: [File(x)]; body: x;",
            "effect File(path: i64);\natom f(x: i64, y: i64) -> i64 effects: [File(y)]; body: x;",
            "effects_widened",
            1,
        ),
    ];

    for (index, (baseline, candidate, expected_status, expected_exit)) in
        cases.into_iter().enumerate()
    {
        write_pair(dir.path(), baseline, candidate);
        let (output, report) = run_json(dir.path());
        assert_eq!(output.status.code(), Some(expected_exit), "case {index}");
        assert_eq!(
            report["atoms"][0]["status"], expected_status,
            "case {index}"
        );
    }
}

#[test]
fn effect_hierarchy_and_negative_effects_follow_narrowing_semantics() {
    let dir = TestDir::new("effect-hierarchy-negative");
    let hierarchy = "effect FileRead;\neffect FileWrite;\n\
                     effect IO includes: [FileRead, FileWrite];\n";
    let cases = [
        (
            format!("{hierarchy}atom f(x: i64) -> i64 effects: [IO]; body: x;"),
            format!("{hierarchy}atom f(x: i64) -> i64 effects: [FileRead]; body: x;"),
            "preserved",
            0,
        ),
        (
            format!("{hierarchy}atom f(x: i64) -> i64 effects: [FileRead]; body: x;"),
            format!("{hierarchy}atom f(x: i64) -> i64 effects: [IO]; body: x;"),
            "effects_widened",
            1,
        ),
        (
            "effect Network;\natom f(x: i64) -> i64 effects: [!Network]; body: x;".to_string(),
            "effect Network;\natom f(x: i64) -> i64 effects: [!Network, !FileRead]; body: x;"
                .to_string(),
            "preserved",
            0,
        ),
        (
            "effect Network;\natom f(x: i64) -> i64 effects: [!Network]; body: x;".to_string(),
            "effect Network;\natom f(x: i64) -> i64 body: x;".to_string(),
            "effects_widened",
            1,
        ),
        (
            "effect UnknownBase;\neffect UnknownCandidate;\n\
             atom f(x: i64) -> i64 effects: [UnknownBase]; body: x;"
                .to_string(),
            "effect UnknownBase;\neffect UnknownCandidate;\n\
             atom f(x: i64) -> i64 effects: [UnknownCandidate]; body: x;"
                .to_string(),
            "effects_widened",
            1,
        ),
    ];

    for (index, (baseline, candidate, expected_status, expected_exit)) in
        cases.into_iter().enumerate()
    {
        write_pair(dir.path(), &baseline, &candidate);
        let (output, report) = run_json(dir.path());
        assert_eq!(output.status.code(), Some(expected_exit), "case {index}");
        assert_eq!(
            report["atoms"][0]["status"], expected_status,
            "case {index}"
        );
        if index == 3 {
            assert_eq!(
                report["atoms"][0]["detail"],
                "candidate drops a forbidden effect"
            );
        }
    }
}

#[test]
fn effect_contract_changes_are_inconclusive_and_unchanged_contracts_shortcut() {
    let dir = TestDir::new("effect-contracts");
    let effect = "effect File;\n";
    write_pair(
        dir.path(),
        &format!(
            "{effect}atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: {{ File: Open }}; effect_post: {{ File: Closed }}; body: x;"
        ),
        &format!(
            "{effect}atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: {{ File: Open }}; effect_post: {{ File: Closed }}; body: x + 1;"
        ),
    );

    let (unchanged_output, unchanged_report) = run_json(dir.path());
    assert_eq!(unchanged_output.status.code(), Some(0));
    assert_eq!(unchanged_report["atoms"][0]["status"], "preserved");
    for field in ["reason_code", "next_check"] {
        assert!(unchanged_report["atoms"][0].get(field).is_none());
        assert!(unchanged_report["atoms"][0]["findings"][0]
            .get(field)
            .is_none());
    }
    assert_eq!(
        unchanged_report["atoms"][0]["detail"],
        "contract text unchanged"
    );

    write_pair(
        dir.path(),
        &format!(
            "{effect}atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: {{ File: Open }}; effect_post: {{ File: Closed }}; body: x;"
        ),
        &format!(
            "{effect}atom f(x: i64) -> i64 effects: [File]; \
             effect_pre: {{ File: Open }}; effect_post: {{ File: Open }}; body: x;"
        ),
    );

    let (changed_output, changed_report) = run_json(dir.path());
    assert_eq!(changed_output.status.code(), Some(1));
    assert_eq!(changed_report["atoms"][0]["status"], "inconclusive");
    assert_inconclusive_guidance(
        dir.path(),
        &changed_report["atoms"][0],
        "effect_state_changed",
    );
    assert_eq!(
        changed_report["atoms"][0]["detail"],
        "effect contracts differ: effect_post"
    );
}

#[test]
fn clause_mode_changes_are_inconclusive_in_both_directions() {
    let dir = TestDir::new("clause-modes");
    let cases = [
        (
            "atom f(x: i64) -> i64 requires assume: x > 0; body: x;",
            "atom f(x: i64) -> i64 requires: x > 0; body: x;",
        ),
        (
            "atom f(x: i64) -> i64 requires: x > 0; body: x;",
            "atom f(x: i64) -> i64 requires assume: x > 0; body: x;",
        ),
    ];

    for (baseline, candidate) in cases {
        write_pair(dir.path(), baseline, candidate);
        let (output, report) = run_json(dir.path());
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(report["atoms"][0]["status"], "inconclusive");
        assert_eq!(report["atoms"][0]["detail"], "clause modes differ");
        assert_inconclusive_guidance(dir.path(), &report["atoms"][0], "clause_mode_changed");
    }
}

#[test]
fn callback_contract_changes_fail_and_unchanged_body_edits_pass() {
    let dir = TestDir::new("callback-contract");
    let callback_contract = "contract(f): requires: x >= 0, ensures: result >= 0;";
    write_pair(
        dir.path(),
        &format!(
            "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
             requires: x >= 0; ensures: result >= 0; {callback_contract} body: x;"
        ),
        "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
         requires: x >= 0; ensures: result >= 0; body: x;",
    );

    let (changed_output, changed_report) = run_json(dir.path());
    assert_eq!(changed_output.status.code(), Some(1));
    assert_eq!(changed_report["atoms"][0]["status"], "inconclusive");
    assert_inconclusive_guidance(
        dir.path(),
        &changed_report["atoms"][0],
        "callback_contract_changed",
    );
    assert_eq!(
        changed_report["atoms"][0]["detail"],
        "callback contract differs: fn_contract_requires"
    );

    write_pair(
        dir.path(),
        &format!(
            "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
             requires: x >= 0; ensures: result >= 0; {callback_contract} body: x;"
        ),
        &format!(
            "atom apply(x: i64, f: atom_ref(i64) -> i64) -> i64 \
             requires: x >= 0; ensures: result >= 0; {callback_contract} body: x + 1;"
        ),
    );

    let (body_only_output, body_only_report) = run_json(dir.path());
    assert_eq!(body_only_output.status.code(), Some(0));
    assert_eq!(body_only_report["atoms"][0]["status"], "preserved");
    assert_eq!(
        body_only_report["atoms"][0]["detail"],
        "contract text unchanged"
    );
}

#[test]
fn refinement_inconclusive_reasons_are_reported() {
    let dir = TestDir::new("inconclusive-reasons");
    for (baseline, candidate, code) in [
        (
            "atom f(n: i64) -> i64 requires: forall(i, 0, n, i >= 0); body: 0;",
            "atom f(n: i64) -> i64 requires: forall(i, 0, n, i >= 0) && forall(j, 0, n, j >= 0); body: 0;",
            "quantifier_diff",
        ),
        (
            "atom f(x: i64) -> i64 ensures: result >= x; body: x;",
            "atom f(x: i64) -> i64 ensures check: result >= x; body: x;",
            "caller_ensures_changed",
        ),
        (
            "atom f(x: i64) -> i64 requires: unknown_predicate(x); body: x;",
            "atom f(x: i64) -> i64 body: x;",
            "unsupported_clause",
        ),
        (
            "atom f(x: i64) -> i64 requires: x + 1; body: x;",
            "atom f(x: i64) -> i64 body: x;",
            "unsupported_clause",
        ),
        (
            "atom f(x: Bad) -> i64 requires: x >= 0; body: x;",
            "type Bad = i64 where unknown_predicate(v); atom f(x: Bad) -> i64 body: x;",
            "parameter_contract_lowering",
        ),
    ] {
        write_pair(dir.path(), baseline, candidate);
        let (output, report) = run_json(dir.path());
        assert_eq!(output.status.code(), Some(1));
        assert_inconclusive_guidance(dir.path(), &report["atoms"][0], code);
    }
}

#[test]
fn baseline_is_parsed_without_resolving_its_imports() {
    let dir = TestDir::new("baseline-import");
    write_pair(
        dir.path(),
        "import \"missing_baseline_dependency.mm\";\n\
         trusted atom f(x: i64) -> i64 ensures: result >= x; body: 0;",
        "atom f(x: i64) -> i64 ensures: result >= x; body: x;",
    );

    let (output, report) = run_json(dir.path());

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(report["atoms"][0]["status"], "preserved");
}

#[test]
fn generic_candidate_is_loaded_from_source_for_matching() {
    let dir = TestDir::new("generic");
    write_pair(
        dir.path(),
        "trusted atom identity<T>(x: T) -> T ensures: result == x; body: x;",
        "atom identity<T>(x: T) -> T body: x;",
    );

    let (output, report) = run_json(dir.path());

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(report["atoms"][0]["name"], "identity");
    assert_eq!(report["atoms"][0]["status"], "post_weakened");
}

#[test]
fn missing_and_unparsable_inputs_are_input_errors() {
    let dir = TestDir::new("input-errors");
    std::fs::write(
        dir.path().join("baseline.mm"),
        "trusted atom f(x: i64) -> i64 body: 0;",
    )
    .expect("write baseline");
    std::fs::write(
        dir.path().join("candidate.mm"),
        "atom f(x: i64) -> i64 body: 0;",
    )
    .expect("write candidate");

    let missing_candidate = run(
        dir.path(),
        &[
            "erosion",
            "missing.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    assert_eq!(missing_candidate.status.code(), Some(4));
    assert!(missing_candidate.stdout.is_empty());

    let missing_baseline = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "missing.mm",
            "--json",
        ],
    );
    assert_eq!(missing_baseline.status.code(), Some(4));

    std::fs::write(dir.path().join("baseline.mm"), "this is not valid mumei\n")
        .expect("write invalid baseline");
    let invalid_baseline = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    assert_eq!(invalid_baseline.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&invalid_baseline.stderr).contains("erosion input error"));

    std::fs::write(
        dir.path().join("baseline.mm"),
        "trusted atom f(x: i64) -> i64 body: 0;",
    )
    .expect("restore valid baseline");
    std::fs::write(dir.path().join("candidate.mm"), "this is not valid mumei\n")
        .expect("write invalid candidate");
    let invalid_candidate = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    assert_eq!(invalid_candidate.status.code(), Some(4));

    std::fs::write(
        dir.path().join("candidate.mm"),
        "import \"missing_candidate_dependency.mm\";\n\
         atom f(x: i64) -> i64 body: 0;",
    )
    .expect("write candidate with unresolved import");
    let candidate_load_failure = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    assert_eq!(candidate_load_failure.status.code(), Some(4));
}

#[test]
fn json_output_is_deterministic_and_added_names_are_sorted() {
    let dir = TestDir::new("deterministic");
    write_pair(
        dir.path(),
        "trusted atom f(x: i64) -> i64 body: 0;",
        "atom f(x: i64) -> i64 body: x;\n\
         atom z() -> i64 body: 0;\n\
         atom a() -> i64 body: 0;",
    );

    let first = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    let second = run(
        dir.path(),
        &[
            "erosion",
            "candidate.mm",
            "--baseline",
            "baseline.mm",
            "--json",
        ],
    );
    let report: Value = serde_json::from_slice(&first.stdout).expect("parse report");

    assert_eq!(first.status.code(), Some(0));
    assert_eq!(first.stdout, second.stdout);
    assert_eq!(report["added"], serde_json::json!(["a", "z"]));
}

#[test]
fn human_summary_is_short_and_does_not_write_a_report_file() {
    let dir = TestDir::new("human");
    write_pair(
        dir.path(),
        "trusted atom f(x: i64) -> i64 body: 0;",
        "atom f(x: i64) -> i64 body: x;",
    );

    let output = run(
        dir.path(),
        &["erosion", "candidate.mm", "--baseline", "baseline.mm"],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert_eq!(output.status.code(), Some(0));
    assert!(stdout.starts_with("Contract erosion pass: 1 checked, 0 eroded, 0 added."));
    assert!(!dir.path().join("erosion_report.json").exists());
}
