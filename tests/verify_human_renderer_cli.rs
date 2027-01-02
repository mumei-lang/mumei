use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn mumei_command(current_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MUMEI_") {
            command.env_remove(name);
        }
    }
    command.current_dir(current_dir);
    command
}

fn verify_command(dir: &Path, input: &str) -> Command {
    let mut command = mumei_command(dir);
    command.args([
        "verify",
        input,
        "--report-dir",
        dir.to_str().expect("utf8 report path"),
    ]);
    command
}

fn run_verify(dir: &Path, source: &str, extra_args: &[&str]) -> Output {
    fs::write(dir.join("input.mm"), source).expect("write input");
    verify_command(dir, "input.mm")
        .args(extra_args)
        .output()
        .expect("run mumei verify")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn temp_case(name: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("u3-{name}-"))
        .tempdir()
        .expect("create tempdir")
}

const SUCCESS_SOURCE: &str = r#"atom increment(n: i64) -> i64
requires: n >= 0;
ensures: result > n;
effects: [];
body: n + 1;
"#;

const TRUSTED_SOURCE: &str = r#"trusted atom external_nonce(x: i64) -> i64
requires: x >= 0;
ensures: result >= 0;
effects: [];
body: x;

atom checked_step(x: i64) -> i64
requires: x >= 0;
ensures: result >= 1;
effects: [];
body: external_nonce(x) + 1;
"#;

const UNVERIFIED_CONTRACT_SOURCE: &str = r#"unverified atom legacy_identity(x: i64) -> i64
requires: x >= 0;
ensures: result == x;
effects: [];
body: x;
"#;

const COVER_UNREACHABLE_SOURCE: &str = r#"atom positive(x: i64) -> i64
requires: x > 0;
cover "neg": x < 0;
body: x;
"#;

const EFFECT_SCOPED_SOURCE: &str = r#"effect FileWrite;

atom write_identity(n: i64) -> i64
requires: true;
ensures: result == n;
effects: [FileWrite];
body: n;
"#;

const ASSUMED_REQUIRES_SOURCE: &str = r#"atom positive(x: i64) -> i64
requires assume: x > 0;
ensures: result > 0;
effects: [];
body: x;
"#;

const CHECKED_ENSURES_FAILURE_SOURCE: &str = r#"atom positive() -> i64
requires: true;
ensures check: result > 0;
effects: [];
body: 0;
"#;

const CALLSITE_PRECONDITION_SOURCE: &str = r#"atom positive(x: i64) -> i64
requires: x > 0;
ensures: result > 0;
effects: [];
body: x;

atom caller() -> i64
requires: true;
ensures: result >= 0;
effects: [];
body: positive(-1);
"#;

const DUPLICATE_REQUIREMENT_MODE_SOURCE: &str = r#"atom guarded(x: i64) -> i64
requires: x > 0;
requires assume: x > 0;
ensures: true;
effects: [];
body: x;

atom caller() -> i64
requires: true;
ensures: true;
effects: [];
body: guarded(-1);
"#;

const REFUTED_SOURCE: &str = r#"atom withdraw(balance: i64, amount: i64) -> i64
requires: balance >= 0 && amount >= 0;
ensures: result >= 0;
effects: [];
body: balance - amount;
"#;

const CONTRADICTION_SOURCE: &str = r#"atom identity(x: i64) -> i64
requires: x > 0 && x < 0;
ensures: result == x;
effects: [];
body: x;
"#;

const VACUITY_SOURCE: &str = r#"atom weak_add(x: i64, y: i64) -> i64
requires: x >= 0 && y >= 0;
ensures: result >= 0;
effects: [];
body: x + y + 1;
"#;

const UNKNOWN_SOURCE: &str = r#"atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
effects: [];
body: 0;
"#;

const UNSUPPORTED_SOURCE: &str = r#"atom symbolic_pow(x: i64, y: i64) -> i64
requires: x >= 0;
ensures: result == x**y && result == x;
effects: [];
body: x;
"#;

const PARSE_ERROR_SOURCE: &str = r#"atom broken(x: i64) -> i64
requires: x >= 0
ensures: result == x;
effects: [];
body: x;
"#;

const TYPE_ERROR_SOURCE: &str = r#"atom nested(xs: [[i64]]) -> i64
requires: true;
ensures: result >= 0;
effects: [];
body: 0;
"#;

#[test]
fn success_output_is_scope_qualified() {
    let dir = temp_case("success");
    let output = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'increment': verified ✅ [scope: i64=int/unbounded, f64=exact-rational, effects=none]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("deductively established claims cover only checked contract obligations"),
        "{stdout}"
    );
    assert!(
        stdout.contains("not established: runtime behavior outside the solver model"),
        "{stdout}"
    );
    assert!(stdout.contains("artifacts: report directory"), "{stdout}");
    assert!(
        stdout.contains("Verification passed: 1 item(s) verified within the declared scope"),
        "{stdout}"
    );
    assert!(output.stderr.is_empty(), "{}", stderr(&output));
}

#[test]
fn semantic_flags_and_declared_effects_are_visible_in_scope() {
    let dir = temp_case("semantic-scope");
    let output = run_verify(
        dir.path(),
        EFFECT_SCOPED_SOURCE,
        &["--bitvec-i64", "--ieee754-f64"],
    );
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'write_identity': verified ✅ [scope: i64=bv64/two's-complement, f64=ieee754-binary64, effects=FileWrite]"
        ),
        "{stdout}"
    );
}

#[test]
fn cached_reuse_is_not_rendered_as_fresh_solver_evidence() {
    let dir = temp_case("cached");
    let first = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    assert!(
        first.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        stdout(&first),
        stderr(&first)
    );

    let second = run_verify(dir.path(), SUCCESS_SOURCE, &[]);
    let stdout = stdout(&second);
    assert!(
        second.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&second)
    );
    assert!(stdout.contains("'increment': skipped (unchanged, cached) ⏩ [scope: cached prior evidence; no fresh solver invocation]"), "{stdout}");
    assert!(
        stdout.contains("boundaries in this run: 1 cached/no fresh solver"),
        "{stdout}"
    );
    assert!(
        stdout.contains("0 item(s) verified within the declared scope, 1 skipped (unchanged)"),
        "{stdout}"
    );
}

#[test]
fn certified_import_reuse_is_not_rendered_as_fresh_solver_evidence() {
    let dir = temp_case("import-reuse");
    fs::write(dir.path().join("library.mm"), SUCCESS_SOURCE).expect("write library");
    let seed = verify_command(dir.path(), "library.mm")
        .arg("--proof-cert")
        .output()
        .expect("certify library");
    assert!(seed.status.success(), "{}", stderr(&seed));

    let output = run_verify(
        dir.path(),
        r#"import "./library.mm" as lib;

atom checked_step(x: i64) -> i64
requires: x >= 0;
ensures: result > x;
body: lib::increment(x);
"#,
        &["--strict-imports", "--cross-spec-files", "library.mm"],
    );
    let stdout = stdout(&output);
    assert!(output.status.success(), "{stdout}\n{}", stderr(&output));
    assert!(
        stdout.contains("'increment': skipped (imported, contract-trusted) [scope: contract boundary reused; no fresh solver evidence in this run]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("'checked_step': verified ✅ [scope:"),
        "{stdout}"
    );
    assert!(!stdout.contains("'increment': verified"), "{stdout}");
    assert!(
        stdout.contains("boundaries in this run: 1 imported-contract reuse"),
        "{stdout}"
    );
}

#[test]
fn proof_store_reuse_is_distinct_from_project_cache_and_fresh_verification() {
    let store = temp_case("proof-store");
    let seed = temp_case("store-seed");
    let consumer = temp_case("store-consumer");
    let verify = |dir: &Path| {
        fs::write(dir.join("input.mm"), SUCCESS_SOURCE).expect("write input");
        let output = verify_command(dir, "input.mm")
            .arg("--proof-store")
            .env("MUMEI_PROOF_STORE", store.path())
            .output()
            .expect("run mumei verify with proof store");
        assert!(
            output.status.success(),
            "{}\n{}",
            stdout(&output),
            stderr(&output)
        );
        stdout(&output)
    };

    let fresh = verify(seed.path());
    assert!(
        fresh.contains("'increment': verified ✅ [scope:"),
        "{fresh}"
    );
    let reused = verify(consumer.path());
    assert!(
        reused.contains("'increment': skipped (reused from proof store) ⏩ [scope: cached prior evidence; no fresh solver invocation]"),
        "{reused}"
    );
    assert!(!reused.contains("'increment': verified"), "{reused}");
    assert!(!reused.contains("skipped (unchanged, cached)"), "{reused}");
    assert!(
        reused.contains("boundaries in this run: 1 cached/no fresh solver"),
        "{reused}"
    );
}

#[test]
fn trusted_atoms_are_not_rendered_as_deductively_verified() {
    let dir = temp_case("trusted");
    let output = run_verify(dir.path(), TRUSTED_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'external_nonce': trusted ✅ [scope: contract trusted; body not established]"
        ),
        "{stdout}"
    );
    assert!(
        stdout.contains("'checked_step': verified ✅ [scope:"),
        "{stdout}"
    );
    assert!(
        stdout.contains("boundaries in this run: 1 trusted"),
        "{stdout}"
    );
    assert!(
        stdout.contains(
            "trusted/unverified atoms are explicit trust boundaries, not caller-trusted deductive evidence"
        ),
        "{stdout}"
    );
}

#[test]
fn unverified_atoms_distinguish_checked_contracts_from_caller_trust() {
    let dir = temp_case("unverified-contract");
    let output = run_verify(dir.path(), UNVERIFIED_CONTRACT_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "'legacy_identity': unverified ⚠️ [scope: declared unverified; i64=int/unbounded, f64=exact-rational, effects=none; solver-checked evidence is not accepted as caller trust]"
        ),
        "{stdout}"
    );
    assert!(
        !stdout.contains("no body/contract evidence established"),
        "{stdout}"
    );
}

#[test]
fn unreachable_cover_is_not_rendered_as_counterexample_repair() {
    let dir = temp_case("cover-unreachable");
    let output = run_verify(dir.path(), COVER_UNREACHABLE_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    for expected in [
        "solver evidence proves the cover clause unreachable; no implementation counterexample is claimed",
        "evidence: reachability refutation for the cover clause; no implementation counterexample is claimed",
        "compare the cover predicate with states reachable under requires and the body",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?}:\n{stdout}");
    }
    assert!(
        !stdout.contains("inspect the counterexample inputs"),
        "{stdout}"
    );
    assert!(!stdout.contains("strengthen requires"), "{stdout}");
}

#[test]
fn assumed_clause_modes_are_explicit_unchecked_boundaries() {
    let dir = temp_case("clause-mode");
    let output = run_verify(dir.path(), ASSUMED_REQUIRES_SOURCE, &[]);
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "clause boundary: requires `x > 0` is a body assumption and not a caller obligation"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("1 clause-mode override(s)"), "{stdout}");
}

#[test]
fn checked_ensures_failure_is_an_obligation_not_a_proof_claim() {
    let dir = temp_case("checked-ensures-failure");
    let output = run_verify(dir.path(), CHECKED_ENSURES_FAILURE_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains(
            "clause boundary: ensures `result > 0` is a body proof obligation and not a caller assumption"
        ),
        "{stdout}"
    );
    assert!(!stdout.contains("is proved from the body"), "{stdout}");
}

#[test]
fn mixed_clause_modes_render_only_the_four_caller_body_boundaries() {
    let dir = temp_case("mixed-clause-modes");
    let output = run_verify(
        dir.path(),
        r#"atom bounded(x: i64) -> i64
requires assume: x >= 0;
requires check: x < 100;
requires: x != 50;
ensures assume: result < 100;
ensures check: result >= 0;
ensures: result == x;
body: x;
"#,
        &[],
    );
    let stdout = stdout(&output);
    assert!(output.status.success(), "{stdout}\n{}", stderr(&output));
    let boundaries: Vec<_> = stdout
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("clause boundary:"))
        .collect();
    assert_eq!(
        boundaries,
        [
            "clause boundary: requires `x >= 0` is a body assumption and not a caller obligation",
            "clause boundary: requires `x < 100` is a caller obligation and not a body assumption",
            "clause boundary: ensures `result < 100` is a caller assumption and not a body proof obligation",
            "clause boundary: ensures `result >= 0` is a body proof obligation and not a caller assumption",
        ],
        "{stdout}"
    );
    assert!(
        stdout.contains("boundaries in this run: 4 clause-mode override(s)"),
        "{stdout}"
    );
}

#[test]
fn duplicate_ordinary_and_assumed_requires_do_not_create_a_net_override() {
    let dir = temp_case("duplicate-clause-mode");
    let output = run_verify(dir.path(), DUPLICATE_REQUIREMENT_MODE_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(!stdout.contains("clause boundary: requires"), "{stdout}");
    assert!(!stdout.contains("clause-mode override(s)"), "{stdout}");
}

#[test]
fn callsite_refutation_uses_error_counterexample_when_report_is_partial() {
    let dir = temp_case("callsite-refuted");
    let output = run_verify(dir.path(), CALLSITE_PRECONDITION_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    for expected in [
        "counterexample inputs for 'caller': x = -1",
        "validation: unvalidated",
        "provenance: complete",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?}:\n{stdout}");
    }
}

#[test]
fn refutation_output_has_counterexample_scope_fidelity_and_next_actions() {
    let dir = temp_case("refuted");
    let output = run_verify(dir.path(), REFUTED_SOURCE, &[]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    for expected in [
        "failure triage for 'withdraw' [scope:",
        "outcome: refuted",
        "violated clause: ensures `result >= 0`",
        "counterexample inputs for 'withdraw': amount = 1, balance = 0",
        "counterexample fidelity: exact; validation: validated; provenance: complete",
        "likely cause: implementation, missing precondition, or overstrong postcondition",
        "1. inspect the counterexample inputs against the body and failed clause",
        "2. fix the body, strengthen requires, or correct the ensures clause",
        "3. rerun `mumei verify` after the edit",
        "repair candidates:",
        "`amount <= balance` [validated for this atom; review caller impact]",
    ] {
        assert!(stdout.contains(expected), "missing {expected:?}:\n{stdout}");
    }
    assert!(
        stderr.contains("Verification: 0 passed, 1 failed"),
        "{stderr}"
    );
    assert!(
        !stdout.contains("Verification: 0 passed, 1 failed"),
        "{stdout}"
    );
    assert!(!stderr.contains("failure triage for"), "{stderr}");
    assert!(!stderr.contains("counterexample inputs for"), "{stderr}");
}

#[test]
fn contradiction_output_is_spec_quality_not_counterexample_evidence() {
    let dir = temp_case("contradiction");
    let output = run_verify(dir.path(), CONTRADICTION_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: contradictory spec"), "{stdout}");
    assert!(
        stdout
            .contains("specification-quality finding; no implementation counterexample is claimed"),
        "{stdout}"
    );
    assert!(
        stdout.contains("remove or weaken the contradictory constraints"),
        "{stdout}"
    );
}

#[test]
fn vacuity_output_is_spec_quality_not_success_evidence() {
    let dir = temp_case("vacuity");
    let output = run_verify(dir.path(), VACUITY_SOURCE, &["--enable-vacuity-check"]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: vacuous"), "{stdout}");
    assert!(
        stdout.contains("not evidence of useful correctness"),
        "{stdout}"
    );
    assert!(stdout.contains("strengthen the postcondition"), "{stdout}");
}

#[test]
fn unknown_output_is_neither_success_nor_counterexample() {
    let dir = temp_case("unknown");
    let output = run_verify(dir.path(), UNKNOWN_SOURCE, &["--solver-timeout", "50"]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("outcome: inconclusive — no success claim and no counterexample evidence"),
        "{stdout}"
    );
    assert!(
        stdout.contains("solver result `unknown` is not a counterexample"),
        "{stdout}"
    );
    assert!(
        stdout.contains("do not treat this run as proof or counterexample evidence"),
        "{stdout}"
    );
    assert!(
        !stdout.contains("counterexample inputs for 'fermat3'"),
        "{stdout}"
    );
    assert!(!stdout.contains("violated clause:"), "{stdout}");
    assert!(!stdout.contains("repair candidates:"), "{stdout}");
    assert!(
        stderr.contains("including 1 solver-inconclusive, not counterexample evidence"),
        "{stderr}"
    );
}

#[test]
fn unsupported_output_keeps_skipped_clause_boundary_visible() {
    let dir = temp_case("unsupported");
    let output = run_verify(dir.path(), UNSUPPORTED_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(
        stdout.contains("'symbolic_pow': unverifiable ⚠️ [scope:"),
        "{stdout}"
    );
    assert!(
        stdout.contains("outcome: unsupported/unverifiable"),
        "{stdout}"
    );
    assert!(
        stdout.contains("replace or isolate the unsupported construct"),
        "{stdout}"
    );
    assert!(
        stdout.contains("1 unverifiable, 1 skipped clause(s)"),
        "{stdout}"
    );
}

#[test]
fn parse_error_output_is_scoped_input_error_without_verify_header() {
    let dir = temp_case("parse-error");
    let output = run_verify(dir.path(), PARSE_ERROR_SOURCE, &[]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(!stdout.contains("Mumei verify: verifying"), "{stdout}");
    assert!(stdout.is_empty(), "{stdout}");
    assert!(stderr.contains("Syntax error(s) in"), "{stderr}");
    assert!(
        stderr.contains(
            "scope: input error before contract obligations; no atoms established or refuted"
        ),
        "{stderr}"
    );
    assert!(
        stderr.contains("next action: fix the syntax/import/resolution error"),
        "{stderr}"
    );
}

#[test]
fn unreadable_input_is_scoped_on_stderr_without_starting_verification() {
    let dir = temp_case("missing-input");
    let output = verify_command(dir.path(), "missing.mm")
        .output()
        .expect("run mumei verify");
    let stderr = stderr(&output);

    assert_eq!(output.status.code(), Some(4), "{stderr}");
    assert!(output.stdout.is_empty(), "{}", stdout(&output));
    assert!(stderr.contains("Could not read 'missing.mm'"), "{stderr}");
    assert!(
        stderr.contains(
            "scope: input error before contract obligations; no atoms established or refuted"
        ),
        "{stderr}"
    );
}

#[test]
fn structured_feedback_parse_error_stays_machine_only() {
    let dir = temp_case("structured-parse-error");
    let input = dir.path().join("input.mm");
    fs::write(&input, PARSE_ERROR_SOURCE).expect("write input");
    let output = mumei_command(dir.path())
        .args([
            "verify",
            input.to_str().expect("utf8 input path"),
            "--emit",
            "structured-feedback",
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ])
        .output()
        .expect("run mumei verify structured feedback");
    let stdout = stdout(&output);
    let stderr = stderr(&output);

    assert_eq!(
        output.status.code(),
        Some(4),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    serde_json::from_str::<serde_json::Value>(&stdout)
        .expect("structured-feedback stdout must be one JSON document");
    assert!(
        !stderr.contains("scope: input error before contract obligations"),
        "{stderr}"
    );
}

#[test]
fn type_error_output_is_scoped_encoding_error() {
    let dir = temp_case("type-error");
    let output = run_verify(dir.path(), TYPE_ERROR_SOURCE, &[]);
    let stdout = stdout(&output);

    assert_eq!(
        output.status.code(),
        Some(1),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("outcome: encoding/type error"), "{stdout}");
    assert!(
        stdout.contains("contract obligation was not evaluated"),
        "{stdout}"
    );
    assert!(
        stdout.contains("fix the reported syntax, type, or encoding error"),
        "{stdout}"
    );
}

#[test]
fn machine_json_output_does_not_include_human_scope_renderer() {
    let dir = temp_case("json");
    let input = dir.path().join("input.mm");
    fs::write(&input, SUCCESS_SOURCE).expect("write input");
    let output = mumei_command(dir.path())
        .args([
            "verify",
            input.to_str().expect("utf8 input path"),
            "--json",
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ])
        .output()
        .expect("run mumei verify");
    let stdout = stdout(&output);

    assert!(
        output.status.success(),
        "stdout:\n{stdout}\nstderr:\n{}",
        stderr(&output)
    );
    let payload = serde_json::from_str::<serde_json::Value>(&stdout)
        .expect("stdout remains one JSON document");
    assert!(payload["structured_feedback"]
        .get("failure_triage")
        .is_none());
    assert!(!stdout.contains("failure triage"), "{stdout}");
    assert!(!stdout.contains("artifacts: report directory"), "{stdout}");
}

#[test]
fn machine_refutation_json_adds_triage_without_replacing_legacy_feedback() {
    let dir = temp_case("json-refutation");
    let output = run_verify(dir.path(), REFUTED_SOURCE, &["--json"]);
    let stdout = stdout(&output);
    let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
    assert_eq!(output.status.code(), Some(1), "{stdout}");
    assert!(output.stderr.is_empty(), "{}", stderr(&output));
    assert_eq!(payload["status"], "failed");
    assert_eq!(payload["exit_code"], 1);
    assert_eq!(payload["atom"], "withdraw");
    assert_eq!(payload["failure_type"], "postcondition_violated");
    assert_eq!(payload["outcome_class"], "refuted");
    assert_eq!(payload["failed_clause"], "result >= 0");
    assert!(payload["counterexample"].is_object());
    let feedback = &payload["structured_feedback"];
    assert_eq!(feedback["status"], "verification_failed");
    assert_eq!(feedback["error_type"], "postcondition_violated");
    assert_eq!(feedback["outcome_class"], "refuted");
    assert_eq!(feedback["failed_clause"], "result >= 0");
    assert!(feedback["location"].is_object());
    assert!(feedback["feedback_instruction"].is_string());
    assert!(feedback["reconstruction_loss"].is_object());
    let triage = &feedback["failure_triage"];
    assert_eq!(triage["category"], "contract_violation");
    assert_eq!(triage["outcome_class"], "refuted");
    assert_eq!(triage["weakening_warning"], false);
    let candidates = triage["repair_candidates"]
        .as_array()
        .expect("repair candidates");
    assert!(candidates.iter().any(|candidate| {
        candidate["clause"] == "amount <= balance" && candidate["validation"] == "validated"
    }));
}

#[test]
fn machine_solver_unknown_is_inconclusive_without_counterexample_evidence() {
    let dir = temp_case("json-unknown");
    let output = run_verify(
        dir.path(),
        UNKNOWN_SOURCE,
        &["--json", "--solver-timeout", "50"],
    );
    let stdout = stdout(&output);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(3), "{stdout}\n{stderr}");
    assert!(stderr.is_empty(), "{stderr}");
    let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
    assert_eq!(payload["exit_code"], 3);
    assert_eq!(payload["status"], "inconclusive");
    assert_eq!(payload["verified"], 0);
    assert_eq!(payload["failed"], 1);
    assert!(
        matches!(
            payload["outcome_class"].as_str(),
            Some("timeout" | "unknown")
        ),
        "{stdout}"
    );
    let diagnostic = &payload["diagnostics"][0];
    assert_eq!(diagnostic["atom"], "fermat3");
    assert!(diagnostic.get("failure_type").is_none(), "{diagnostic}");
    assert!(diagnostic["tags"]
        .as_array()
        .expect("diagnostic tags")
        .iter()
        .any(|tag| tag == "z3_unknown"));
    let feedback = &payload["structured_feedback"][0];
    assert_eq!(feedback["outcome_class"], payload["outcome_class"]);
    assert_eq!(feedback["error_type"], serde_json::Value::Null);
    assert_eq!(
        feedback["failure_triage"]["category"],
        "solver_inconclusive"
    );
    assert_eq!(
        feedback["feedback_instruction"],
        feedback["failure_triage"]["guidance"][0]
    );
    assert!(payload.get("counterexample").is_none(), "{stdout}");
    assert_eq!(
        feedback.get("reconstruction_loss"),
        Some(&serde_json::Value::Null)
    );
}

#[test]
fn mixed_ensures_reports_follow_the_selected_verdict() {
    let clause = "x * x * x + y * y * y != z * z * z";
    for (ensures, expected_exit) in [
        (
            format!("{clause} && result > 0 && result == x**y && result <= 1"),
            3,
        ),
        (format!("result > 0 && {clause}"), 1),
    ] {
        let dir = temp_case("mixed-ensures");
        let source = UNKNOWN_SOURCE.replace(clause, &ensures);
        let output = run_verify(
            dir.path(),
            &source,
            &["--json", "--solver-timeout", "50", "--emit", "sarif"],
        );
        let stdout = stdout(&output);
        let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
        assert_eq!(output.status.code(), Some(expected_exit), "{stdout}");
        assert_eq!(payload["exit_code"], expected_exit);
        let diagnostic = &payload["diagnostics"][0];
        let report: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join("report.json")).expect("read report"))
                .expect("parse report");
        if expected_exit == 3 {
            assert_eq!(payload["status"], "inconclusive");
            assert!(diagnostic.get("failure_type").is_none(), "{diagnostic}");
            assert!(payload.get("counterexample").is_none(), "{stdout}");
            assert!(!stdout.contains("postcondition_violated"), "{stdout}");
            for artifact in [&payload, &report] {
                assert_eq!(artifact["status"], "inconclusive");
                assert_eq!(artifact["skipped_clauses"], 1);
                assert_eq!(artifact["partial"], true);
                assert!(artifact.get("counterexample").is_none(), "{artifact}");
                assert!(artifact.get("failure_type").is_none(), "{artifact}");
                let outcomes = artifact["ensures_outcomes"]
                    .as_array()
                    .expect("ensures outcomes");
                assert_eq!(
                    outcomes[0],
                    serde_json::json!({"clause": clause, "outcome": "unknown"})
                );
                assert_eq!(outcomes[1]["outcome"], "always_false");
                assert_eq!(outcomes[2]["outcome"], "skipped");
                assert_eq!(outcomes[3]["outcome"], "proved");
            }
            let sarif: serde_json::Value = serde_json::from_slice(
                &fs::read(dir.path().join("report.sarif")).expect("read SARIF"),
            )
            .expect("parse SARIF");
            let results = sarif["runs"][0]["results"]
                .as_array()
                .expect("SARIF results");
            assert!(
                results.iter().any(|result| {
                    result["ruleId"] == "unknown" && result["properties"]["clause"] == clause
                }),
                "{sarif}"
            );
            assert!(
                results.iter().any(|result| result["ruleId"] == "skipped"),
                "{sarif}"
            );
            assert!(
                !results
                    .iter()
                    .any(|result| result["ruleId"] == "postcondition_violated"),
                "{sarif}"
            );
        } else {
            assert_eq!(payload["status"], "failed");
            assert_eq!(diagnostic["failure_type"], "postcondition_violated");
            assert!(payload["counterexample"].is_object(), "{stdout}");
            assert_eq!(report["outcome_class"], "refuted");
            assert_eq!(report["failure_type"], "postcondition_violated");
            assert_eq!(report["failed_clause"], "result > 0");
        }
    }
}

#[test]
fn mixed_ensures_with_resource_limit_only_report_refutation_when_selected() {
    let clause = "x * x * x + y * y * y != z * z * z";
    let source = UNKNOWN_SOURCE.replace(clause, &format!("{clause} && result > 0"));
    for (limit, timeout, expected_exit) in [("10000", "5000", 3), ("100000000", "50", 1)] {
        let dir = temp_case("mixed-ensures-resource-limit");
        let output = run_verify(
            dir.path(),
            &source,
            &[
                "--json",
                "--solver-timeout",
                timeout,
                "--verifier-resource-limit",
                limit,
            ],
        );
        let stdout = stdout(&output);
        let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
        assert_eq!(output.status.code(), Some(expected_exit), "{stdout}");
        assert_eq!(payload["exit_code"], expected_exit);
        assert_eq!(payload["verifier_resource"]["unknown_retry_fired"], true);
        if expected_exit == 3 {
            assert_eq!(payload["verifier_resource"]["exhausted"], true);
            assert_eq!(payload["outcome_class"], "resource_limit");
            assert!(payload.get("counterexample").is_none(), "{stdout}");
            assert!(!stdout.contains("postcondition_violated"), "{stdout}");
        } else {
            assert_eq!(payload["verifier_resource"]["exhausted"], false);
            assert_eq!(payload["outcome_class"], "refuted");
            assert_eq!(payload["failure_type"], "postcondition_violated");
            assert_eq!(payload["failed_clause"], "result > 0");
            assert!(payload["counterexample"].is_object(), "{stdout}");
        }
    }
}

#[cfg(unix)]
#[test]
fn stale_refutation_report_is_ignored_when_unlink_fails() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_case("stale-refutation-report");
    let refuted = UNKNOWN_SOURCE.replace("x * x * x + y * y * y != z * z * z", "result > 0");
    let args = ["--json", "--solver-timeout", "50", "--emit", "sarif"];
    let output = run_verify(dir.path(), &refuted, &args);
    assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
    let report = dir.path().join("report.json");
    assert!(fs::read_to_string(&report)
        .expect("read refutation report")
        .contains("postcondition_violated"));

    let permissions = fs::metadata(dir.path())
        .expect("report directory")
        .permissions();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555))
        .expect("prevent removal of the report");
    let output = run_verify(dir.path(), UNKNOWN_SOURCE, &args);
    fs::set_permissions(dir.path(), permissions).expect("restore directory permissions");

    let stdout = stdout(&output);
    let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
    assert_eq!(output.status.code(), Some(3), "{stdout}");
    assert_eq!(payload["exit_code"], 3);
    assert_eq!(payload["status"], "inconclusive");
    assert!(payload.get("counterexample").is_none(), "{stdout}");
    assert!(!stdout.contains("postcondition_violated"), "{stdout}");
    let sarif: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("report.sarif")).expect("read SARIF"))
            .expect("parse SARIF");
    let results = sarif["runs"][0]["results"]
        .as_array()
        .expect("SARIF results");
    assert_eq!(results.len(), 1, "{sarif}");
    assert_eq!(results[0]["ruleId"], "unknown");
    assert_eq!(results[0]["kind"], "review");
}

#[test]
fn machine_parse_error_is_input_error_without_atom_evidence() {
    let dir = temp_case("json-parse-error");
    let output = run_verify(dir.path(), PARSE_ERROR_SOURCE, &["--json"]);
    let stdout = stdout(&output);
    let stderr = stderr(&output);
    assert_eq!(output.status.code(), Some(4), "{stdout}\n{stderr}");
    let payload: serde_json::Value = serde_json::from_str(&stdout).expect("one JSON document");
    assert_eq!(payload["exit_code"], 4);
    assert_eq!(payload["status"], "input_error");
    assert_eq!(payload["outcome_class"], "encoding_error");
    for key in ["verified", "failed", "unverifiable", "skipped"] {
        assert_eq!(payload[key], 0, "{stdout}");
    }
    let diagnostics = payload["diagnostics"]
        .as_array()
        .expect("input diagnostics");
    assert_eq!(diagnostics.len(), 1, "{stdout}");
    let diagnostic = &diagnostics[0];
    assert_eq!(diagnostic["code"], "input_error");
    assert_eq!(diagnostic["severity"], "error");
    assert_eq!(diagnostic["atom"], "");
    assert_eq!(diagnostic["message"], payload["raw_reason"]);
    assert!(payload.get("counterexample").is_none(), "{stdout}");
    assert!(stderr.contains("Syntax error(s) in"), "{stderr}");
    assert!(
        !stderr.contains("scope: input error before contract obligations"),
        "{stderr}"
    );
}

#[test]
fn human_rendering_explicitly_warns_about_a_weakened_postcondition() {
    let dir = temp_case("weakening-review");
    let output = run_verify(
        dir.path(),
        "atom f(x: i64) -> i64
         requires: x < 0; ensures: result < 0; effects: []; body: x + 1;",
        &[],
    );
    let stdout = stdout(&output);
    assert_eq!(
        output.status.code(),
        Some(1),
        "{stdout}\n{}",
        stderr(&output)
    );
    assert!(stdout.contains("repair candidates:"), "{stdout}");
    assert!(
        stdout.contains("`(result < 0) || (x == -1)` [review-only, weakens contract]"),
        "{stdout}"
    );
    assert!(!stdout.contains("`x >= 0` [validated"), "{stdout}");
}
