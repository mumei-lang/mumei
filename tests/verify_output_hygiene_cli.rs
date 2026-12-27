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

fn run(current_dir: &Path, args: &[&str]) -> Output {
    mumei_command(current_dir)
        .args(args)
        .output()
        .expect("run mumei")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const SUCCESS_SOURCE: &str = r#"atom increment(n: i64) -> i64
requires: n >= 0;
ensures: result > n;
effects: [];
body: n + 1;
"#;

const REFUTED_SOURCE: &str = r#"atom withdraw(balance: i64, amount: i64) -> i64
requires: balance >= 0 && amount >= 0;
ensures: result >= 0;
effects: [];
body: balance - amount;
"#;

#[test]
fn opt_in_scalar_repro_replays_the_same_failed_clause() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("withdraw.mm"), REFUTED_SOURCE).unwrap();
    let baseline = run(dir.path(), &["verify", "withdraw.mm", "--json"]);
    let baseline_json: serde_json::Value = serde_json::from_slice(&baseline.stdout).unwrap();
    assert_eq!(baseline.status.code(), Some(1), "{}", stderr(&baseline));
    assert_eq!(baseline_json["exit_code"], 1);
    for suffix in ["json", "mm"] {
        assert!(!dir.path().join(format!("withdraw.repro.{suffix}")).exists());
    }

    let emitted = run(
        dir.path(),
        &[
            "verify",
            "withdraw.mm",
            "--json",
            "--emit",
            "repro",
            "--report-dir",
            "reports",
        ],
    );
    assert_eq!(emitted.status.code(), Some(1), "{}", stderr(&emitted));
    let emitted_json: serde_json::Value = serde_json::from_slice(&emitted.stdout).unwrap();
    assert_eq!(emitted_json["exit_code"], 1);
    assert_eq!(
        emitted_json["outcome_class"],
        baseline_json["outcome_class"]
    );
    let artifact: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("reports/withdraw.repro.json")).unwrap())
            .unwrap();
    assert_eq!(artifact["schema"], "mumei.counterexample_repro/v1");
    assert_eq!(artifact["atom_name"], "withdraw");
    assert_eq!(artifact["violated_clause"], "result >= 0");
    assert_eq!(artifact["fidelity"], "exact");
    assert_eq!(
        artifact["minimized_inputs"],
        serde_json::json!({"amount":"1", "balance":"0"})
    );
    assert!(!dir.path().join("withdraw.repro.mm").exists());
    assert!(!dir.path().join("withdraw.repro.json").exists());

    let replay = run(
        dir.path(),
        &["verify", "reports/withdraw.repro.mm", "--json"],
    );
    assert_eq!(replay.status.code(), Some(1), "{}", stderr(&replay));
    let replay_json: serde_json::Value = serde_json::from_slice(&replay.stdout).unwrap();
    assert_eq!(replay_json["exit_code"], 1);
    assert_eq!(replay_json["outcome_class"], "refuted");
    assert_eq!(replay_json["failure_type"], "postcondition_violated");
    assert_eq!(replay_json["failed_clause"], artifact["violated_clause"]);
}

#[test]
fn opt_in_repro_does_not_create_a_witness_for_a_verified_atom() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("increment.mm"), SUCCESS_SOURCE).unwrap();
    let verify = run(dir.path(), &["verify", "increment.mm", "--emit", "repro"]);
    assert!(verify.status.success(), "{}", stderr(&verify));
    assert!(!dir.path().join("increment.repro.json").exists());
    assert!(!dir.path().join("increment.repro.mm").exists());
}

#[test]
fn replay_of_an_input_dependent_clause_is_a_body_refutation() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("input.mm"),
        "atom input_clause(x: i64) -> i64 requires: true; ensures: x >= 0; body: x;",
    )
    .unwrap();
    let original = run(
        dir.path(),
        &["verify", "input.mm", "--emit", "repro", "--json"],
    );
    assert_eq!(original.status.code(), Some(1), "{}", stderr(&original));
    let artifact: serde_json::Value =
        serde_json::from_slice(&fs::read(dir.path().join("input.repro.json")).unwrap()).unwrap();
    assert_eq!(artifact["violated_clause"], "x >= 0");
    let replay = run(dir.path(), &["verify", "input.repro.mm", "--json"]);
    let report: serde_json::Value = serde_json::from_slice(&replay.stdout).unwrap();
    assert_eq!(replay.status.code(), Some(1), "{}", stderr(&replay));
    assert_eq!(report["exit_code"], 1);
    assert_eq!(report["outcome_class"], "refuted");
    assert_eq!(report["failure_type"], "postcondition_violated");
}

#[test]
fn opt_in_repro_reports_artifact_write_failure() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("withdraw.mm"), REFUTED_SOURCE).unwrap();
    fs::create_dir(dir.path().join("withdraw.repro.mm")).unwrap();
    let verify = run(
        dir.path(),
        &["verify", "withdraw.mm", "--emit", "repro", "--json"],
    );
    assert_eq!(verify.status.code(), Some(5), "{}", stderr(&verify));
    assert!(stderr(&verify).contains("Failed to write counterexample repro"));
    assert!(!dir.path().join("withdraw.repro.json").exists());
}

#[test]
fn init_template_verifies_successfully() {
    let dir = tempfile::tempdir().expect("create init test directory");

    let init = run(dir.path(), &["init", "sample"]);
    assert!(
        init.status.success(),
        "init failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&init),
        stderr(&init)
    );

    let project = dir.path().join("sample");
    let verify = run(&project, &["verify", "src/main.mm"]);
    assert!(
        verify.status.success(),
        "generated project did not verify\nstdout:\n{}\nstderr:\n{}",
        stdout(&verify),
        stderr(&verify)
    );
    assert!(stdout(&verify).contains("'clamp': verified"));
    assert!(!stderr(&verify).contains("[metrics]"));
    let gitignore = fs::read_to_string(project.join(".gitignore")).expect("read .gitignore");
    for ignored in [".mumei/", "report.json", "cross_spec.json"] {
        assert!(gitignore.lines().any(|line| line == ignored));
    }
}

#[test]
fn successful_verification_hides_internal_metrics_by_default() {
    let dir = tempfile::tempdir().expect("create verify test directory");
    let input = dir.path().join("input.mm");
    fs::write(&input, SUCCESS_SOURCE).expect("write input");

    let verify = run(
        dir.path(),
        &[
            "verify",
            input.to_str().expect("utf8 input path"),
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ],
    );

    assert!(
        verify.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&verify),
        stderr(&verify)
    );
    assert!(!stderr(&verify).contains("[metrics]"));
}

#[test]
fn verification_metrics_are_available_through_explicit_debug_opt_in() {
    let dir = tempfile::tempdir().expect("create verify test directory");
    let input = dir.path().join("input.mm");
    fs::write(&input, SUCCESS_SOURCE).expect("write input");

    let output = mumei_command(dir.path())
        .env("MUMEI_ENABLE_VERIFICATION_METRICS", "1")
        .args([
            "verify",
            input.to_str().expect("utf8 input path"),
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ])
        .output()
        .expect("run mumei");

    assert!(
        output.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&output),
        stderr(&output)
    );
    assert!(stderr(&output).contains("[metrics] atom 'increment'"));
}

#[test]
fn refuted_atom_prints_counterexample_values_without_debug_structures() {
    let dir = tempfile::tempdir().expect("create verify test directory");
    let input = dir.path().join("input.mm");
    fs::write(&input, REFUTED_SOURCE).expect("write input");

    let verify = run(
        dir.path(),
        &[
            "verify",
            input.to_str().expect("utf8 input path"),
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ],
    );
    let stdout = stdout(&verify);
    let stderr = stderr(&verify);

    assert_eq!(
        verify.status.code(),
        Some(1),
        "unexpected status\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(stdout.contains("counterexample inputs for 'withdraw'"));
    assert!(!stdout.contains("LossEntry {"));
    assert!(!stdout.contains("LossComponent {"));
    assert!(!stderr.contains("[metrics]"));
}

#[test]
fn json_stdout_stays_machine_readable_without_metrics_noise() {
    let dir = tempfile::tempdir().expect("create verify test directory");
    let input = dir.path().join("input.mm");
    fs::write(&input, SUCCESS_SOURCE).expect("write input");

    let verify = run(
        dir.path(),
        &[
            "verify",
            input.to_str().expect("utf8 input path"),
            "--json",
            "--report-dir",
            dir.path().to_str().expect("utf8 report path"),
        ],
    );

    assert!(
        verify.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        stdout(&verify),
        stderr(&verify)
    );
    serde_json::from_slice::<serde_json::Value>(&verify.stdout).expect("valid stdout JSON");
    assert!(!stderr(&verify).contains("[metrics]"));
}

#[test]
fn loss_vector_file_preserves_scoped_human_output() {
    for (source, exit_code, human_scope) in [
        (
            SUCCESS_SOURCE,
            0,
            "'increment': verified ✅ [scope: i64=int/unbounded, f64=exact-rational, effects=none]",
        ),
        (
            REFUTED_SOURCE,
            1,
            "failure triage for 'withdraw' [scope: i64=int/unbounded, f64=exact-rational, effects=none]",
        ),
    ] {
        let dir = tempfile::tempdir().expect("create verify test directory");
        fs::write(dir.path().join("input.mm"), source).expect("write input");
        let output = run(
            dir.path(),
            &[
                "verify",
                "input.mm",
                "--report-dir",
                ".",
                "--emit",
                "loss-vector",
                "--output",
                "loss.json",
            ],
        );
        let stdout = stdout(&output);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(exit_code), "{stdout}\n{stderr}");
        assert!(stdout.contains(human_scope), "{stdout}");
        assert!(stdout.contains("Loss vector written to: loss.json"), "{stdout}");
        assert!(!stdout.contains("\"reconstruction_loss\":"), "{stdout}");
        let loss: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.path().join("loss.json")).expect("read loss vector"))
                .expect("loss vector is one JSON document");
        if exit_code == 0 {
            assert_eq!(loss["status"], "verification_passed");
            assert_eq!(loss.get("reconstruction_loss"), Some(&serde_json::Value::Null));
        } else {
            assert!(stdout.contains("outcome: refuted"), "{stdout}");
            assert_eq!(loss["status"], "verification_failed");
            assert_eq!(loss["error_type"], "postcondition_violated");
            let reconstruction = &loss["reconstruction_loss"];
            assert_eq!(reconstruction["violated_property"], "result >= 0");
            assert_eq!(
                reconstruction["counter_example"],
                serde_json::json!({"amount": "1", "balance": "0"})
            );
        }
    }
}

#[test]
fn loss_vector_stdout_is_machine_only_without_an_output_file() {
    let dir = tempfile::tempdir().expect("create verify test directory");
    fs::write(dir.path().join("input.mm"), REFUTED_SOURCE).expect("write input");
    let output = run(
        dir.path(),
        &[
            "verify",
            "input.mm",
            "--report-dir",
            ".",
            "--emit",
            "loss-vector",
        ],
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "{}\n{}",
        stdout(&output),
        stderr(&output)
    );
    let loss: serde_json::Value = serde_json::from_slice(&output.stdout)
        .expect("stdout contains only one loss-vector JSON document");
    assert_eq!(loss["status"], "verification_failed");
    assert_eq!(loss["error_type"], "postcondition_violated");
    assert!(!stderr(&output).contains("failure triage for"));
}
