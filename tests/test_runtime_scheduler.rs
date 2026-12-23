use mumei_core::wake_debt::{
    account_wait, LockOrder, WaitEvent, WaitPoint, WaitScope, WakeDebt, WakeSource,
};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const SCHEMA_VERSION: &str = "mumei.runtime-scheduler-report/v1";
const BOUNDARY_STATEMENT: &str = "Finite deterministic schedule replay and isolated subprocess fault-injection sensitivity only; wall-clock budgets guard against stalled test processes and are not a liveness proof. Production builds omit MUMEI_RUNTIME_TEST_HOOKS.";
const DEFAULT_BUDGET_MS: u64 = 1500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ScheduleRunRecord {
    schedule: String,
    seed: u64,
    fault: String,
    outcome: String,
    incomplete_execution: bool,
    termination_reason: String,
    budget_ms: u64,
    call_path: Vec<String>,
    failure_detail: Option<String>,
    distinguished_from_baseline: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct ScheduleReportSummary {
    baseline_total: usize,
    baseline_completed: usize,
    fault_total: usize,
    fault_distinguished: usize,
    fault_incomplete_executions: usize,
    fault_assertion_failures: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct RuntimeSchedulerReport {
    schema_version: String,
    boundary: String,
    runs: Vec<ScheduleRunRecord>,
    summary: ScheduleReportSummary,
}

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn compile_harness(dir: &Path) -> PathBuf {
    let binary = dir.join("runtime_scheduler_harness");
    let build = Command::new("cc")
        .args([
            "-std=c11",
            "-Wall",
            "-Wextra",
            "-Werror",
            "-pthread",
            "-DMUMEI_RUNTIME_TEST_HOOKS",
        ])
        .arg(repo_root().join("runtime/mumei_runtime.c"))
        .arg(repo_root().join("tests/fixtures/runtime_scheduler_harness.c"))
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("compile runtime_scheduler_harness");
    assert!(
        build.status.success(),
        "harness build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    binary
}

fn run_isolated_subprocess(
    binary: &Path,
    schedule: &str,
    seed: u64,
    fault: &str,
    budget_ms: u64,
) -> ScheduleRunRecord {
    let mut child = Command::new(binary)
        .arg(schedule)
        .arg(seed.to_string())
        .arg(fault)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn isolated scheduler subprocess");

    let mut stdout_pipe = child.stdout.take().expect("capture stdout");
    let mut stderr_pipe = child.stderr.take().expect("capture stderr");

    // Drain pipes on reader threads so partial line-buffered EVENT traces
    // cannot fill the OS pipe buffer before a stalled mutant hits budget_ms.
    let stdout_reader = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout_pipe.read_to_string(&mut buf);
        buf
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stderr_pipe.read_to_string(&mut buf);
        buf
    });

    let deadline = Instant::now() + Duration::from_millis(budget_ms);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait().expect("poll child status") {
            Some(status) => break status,
            None => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().expect("reap killed child");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    };

    let stdout = stdout_reader.join().expect("join stdout reader");
    let stderr = stderr_reader.join().expect("join stderr reader");

    let mut call_path = Vec::new();
    let mut assert_fail: Option<String> = None;
    let mut saw_completed_marker = false;

    for line in stdout.lines() {
        if let Some(ev) = line.strip_prefix("EVENT ") {
            call_path.push(ev.to_string());
        } else if let Some(msg) = line.strip_prefix("ASSERT_FAIL ") {
            assert_fail = Some(msg.to_string());
        } else if line == "RESULT completed=1 assertions_passed=1" {
            saw_completed_marker = true;
        }
    }

    let (outcome, incomplete_execution, termination_reason, failure_detail) = if timed_out {
        (
            "incomplete_execution".to_string(),
            true,
            "budget_exceeded".to_string(),
            Some(format!(
                "wall-clock test protection budget ({budget_ms}ms) exceeded with {} recorded events",
                call_path.len()
            )),
        )
    } else if status.success() && saw_completed_marker {
        (
            "completed".to_string(),
            false,
            "completed".to_string(),
            None,
        )
    } else if status.code() == Some(2) {
        (
            "assertion_failed".to_string(),
            false,
            "assertion_failed".to_string(),
            assert_fail.or_else(|| Some(stderr.trim().to_string())),
        )
    } else {
        (
            "incomplete_execution".to_string(),
            true,
            "signal_terminated".to_string(),
            Some(format!(
                "unexpected exit status {status}: {}",
                stderr.trim()
            )),
        )
    };

    ScheduleRunRecord {
        schedule: schedule.to_string(),
        seed,
        fault: fault.to_string(),
        outcome,
        incomplete_execution,
        termination_reason,
        budget_ms,
        call_path,
        failure_detail,
        distinguished_from_baseline: None,
    }
}

#[test]
fn production_runtime_build_omits_all_test_hooks_and_compiles_cleanly() {
    let dir = tempfile::tempdir().expect("tempdir");
    let obj = dir.path().join("mumei_runtime_prod.o");
    let build = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pthread", "-c"])
        .arg(repo_root().join("runtime/mumei_runtime.c"))
        .arg("-o")
        .arg(&obj)
        .output()
        .expect("compile production runtime object");
    assert!(
        build.status.success(),
        "production runtime build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let nm = Command::new("nm")
        .arg(&obj)
        .output()
        .expect("inspect production object symbols");
    assert!(nm.status.success(), "nm failed");
    let symbols = String::from_utf8_lossy(&nm.stdout);
    assert!(
        !symbols.contains("__mumei_test_") && !symbols.contains("g_mumei_test_"),
        "production runtime object must not contain test-hook symbols:\n{symbols}"
    );
}

#[test]
fn deterministic_schedules_complete_and_distinguish_all_known_runtime_faults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile_harness(dir.path());

    // Representative schedule x fault matrix.
    // Every baseline schedule must complete; every predefined fault must be
    // distinguished from its matching baseline (either via state/event
    // assertion or via bounded incomplete_execution in an isolated subprocess).
    let baseline_cases: &[(&str, u64)] = &[
        ("blocked_recv_woken_by_cancel", 1),
        ("cancelled_recv_preserves_queued_value", 1),
        ("blocked_send_woken_by_cancel", 1),
        ("blocked_recv_woken_by_send", 1),
        ("blocked_group_wait_woken_by_cancel", 1),
        ("blocked_group_wait_woken_by_complete", 1),
        ("any_group_winner_race_and_join", 0),
        ("any_group_winner_race_and_join", 1),
        ("nested_group_cancel_wakes_blocked_child", 1),
    ];

    let fault_cases: &[(&str, u64, &str, &str)] = &[
        (
            "blocked_recv_woken_by_cancel",
            1,
            "drop_cancel_chan_broadcast",
            "incomplete_execution",
        ),
        (
            "blocked_send_woken_by_cancel",
            1,
            "drop_cancel_chan_broadcast",
            "incomplete_execution",
        ),
        (
            "nested_group_cancel_wakes_blocked_child",
            1,
            "drop_cancel_chan_broadcast",
            "incomplete_execution",
        ),
        (
            "blocked_group_wait_woken_by_cancel",
            1,
            "drop_cancel_group_broadcast",
            "incomplete_execution",
        ),
        (
            "cancelled_recv_preserves_queued_value",
            1,
            "cancel_consumes_queued_value",
            "assertion_failed",
        ),
        (
            "any_group_winner_race_and_join",
            0,
            "complete_allows_double_winner",
            "assertion_failed",
        ),
        (
            "any_group_winner_race_and_join",
            1,
            "complete_allows_double_winner",
            "assertion_failed",
        ),
        (
            "blocked_recv_woken_by_send",
            1,
            "drop_send_wakeup",
            "incomplete_execution",
        ),
        (
            "blocked_group_wait_woken_by_complete",
            1,
            "drop_complete_signal",
            "incomplete_execution",
        ),
    ];

    let mut runs = Vec::new();
    let mut baseline_completed = 0usize;

    for &(schedule, seed) in baseline_cases {
        let rec = run_isolated_subprocess(&binary, schedule, seed, "none", DEFAULT_BUDGET_MS);
        assert_eq!(
            rec.outcome, "completed",
            "baseline schedule {schedule} (seed={seed}) did not complete: {rec:?}"
        );
        assert!(!rec.incomplete_execution);
        assert!(
            !rec.call_path.is_empty(),
            "baseline schedule {schedule} recorded an empty call_path"
        );
        baseline_completed += 1;
        runs.push(rec);
    }

    let mut fault_distinguished = 0usize;
    let mut fault_incomplete_executions = 0usize;
    let mut fault_assertion_failures = 0usize;

    for &(schedule, seed, fault, expected_outcome) in fault_cases {
        // Use a shorter wall-clock protection budget for isolated fault runs so
        // stalled waiters terminate promptly while still recording partial traces.
        let budget = if expected_outcome == "incomplete_execution" {
            400
        } else {
            DEFAULT_BUDGET_MS
        };
        let mut rec = run_isolated_subprocess(&binary, schedule, seed, fault, budget);
        let distinguished = rec.outcome != "completed";
        rec.distinguished_from_baseline = Some(distinguished);

        assert_eq!(
            rec.outcome, expected_outcome,
            "fault {fault} on {schedule} (seed={seed}) had unexpected outcome: {rec:?}"
        );
        assert!(
            distinguished,
            "fault {fault} on {schedule} was not distinguished from baseline"
        );
        assert!(
            !rec.call_path.is_empty(),
            "fault {fault} on {schedule} must preserve partial call_path up to failure/stall"
        );

        if rec.incomplete_execution {
            assert_eq!(rec.termination_reason, "budget_exceeded");
            fault_incomplete_executions += 1;
        } else {
            assert_eq!(rec.termination_reason, "assertion_failed");
            fault_assertion_failures += 1;
        }
        fault_distinguished += 1;
        runs.push(rec);
    }

    let report = RuntimeSchedulerReport {
        schema_version: SCHEMA_VERSION.to_string(),
        boundary: BOUNDARY_STATEMENT.to_string(),
        runs,
        summary: ScheduleReportSummary {
            baseline_total: baseline_cases.len(),
            baseline_completed,
            fault_total: fault_cases.len(),
            fault_distinguished,
            fault_incomplete_executions,
            fault_assertion_failures,
        },
    };

    assert_eq!(
        report.summary.baseline_completed,
        report.summary.baseline_total
    );
    assert_eq!(
        report.summary.fault_distinguished,
        report.summary.fault_total
    );
    assert!(report.summary.fault_incomplete_executions >= 1);
    assert!(report.summary.fault_assertion_failures >= 1);

    use WaitPoint::{ChannelReceive, ChannelSend, GroupAny};
    use WakeSource::{ChannelFilled, CooperativeCancellation, WinnerPublished};
    for (schedule, wait_prefix, done, point, source) in [
        (
            "blocked_recv_woken_by_cancel",
            "wait_chan_recv_enter(target=0,",
            "chan_recv_done(target=0,detail=-1)",
            ChannelReceive,
            CooperativeCancellation,
        ),
        (
            "nested_group_cancel_wakes_blocked_child",
            "wait_chan_recv_enter(target=3,",
            "chan_recv_done(target=3,detail=-1)",
            ChannelReceive,
            CooperativeCancellation,
        ),
        (
            "blocked_send_woken_by_cancel",
            "wait_chan_send_enter(target=1,",
            "chan_send_done(target=1,detail=0)",
            ChannelSend,
            CooperativeCancellation,
        ),
        (
            "blocked_recv_woken_by_send",
            "wait_chan_recv_enter(target=2,",
            "chan_recv_done(target=2,detail=41)",
            ChannelReceive,
            ChannelFilled,
        ),
        (
            "blocked_group_wait_woken_by_cancel",
            "wait_group_any_enter(target=3,",
            "group_wait_done(target=3,detail=0)",
            GroupAny,
            CooperativeCancellation,
        ),
        (
            "blocked_group_wait_woken_by_complete",
            "wait_group_any_enter(target=4,",
            "group_wait_done(target=4,detail=1)",
            GroupAny,
            WinnerPublished,
        ),
    ] {
        let mut observed_completion = false;
        let mut observed_incomplete = false;
        for run in report.runs.iter().filter(|run| run.schedule == schedule) {
            let wait = run
                .call_path
                .iter()
                .position(|event| event.starts_with(wait_prefix))
                .expect("observed wait entry");
            let mut events = vec![WaitEvent::Blocked];
            let expected = if run.incomplete_execution {
                observed_incomplete = true;
                assert!(!run.call_path.iter().any(|event| event == done));
                events.push(WaitEvent::TimeoutElapsed);
                WakeDebt::Outstanding
            } else {
                observed_completion = true;
                assert!(run.call_path[wait + 1..].iter().any(|event| event == done));
                events.push(WaitEvent::Exited(source));
                WakeDebt::Discharged(source)
            };
            // These harness-specific exits are observations, not proof of the source rule.
            let accounting = account_wait(
                point,
                WaitScope::OutsideAcquire,
                LockOrder::NotChecked,
                &events,
            )
            .expect("account for observed wait");
            assert_eq!(accounting.wake_debt, expected, "{run:?}");
            assert_eq!(
                accounting.exit_source,
                (!run.incomplete_execution).then_some(source),
                "{run:?}",
            );
        }
        assert!(
            observed_completion && observed_incomplete,
            "expected both observations for {schedule}"
        );
    }

    // Verify JSON serialization round-trips and matches the committed schema.
    let serialized = serde_json::to_value(&report).expect("serialize report");
    assert_eq!(serialized["schema_version"], SCHEMA_VERSION);
    assert!(
        serialized["runs"].as_array().unwrap().len() == baseline_cases.len() + fault_cases.len()
    );

    let schema_text =
        std::fs::read_to_string(repo_root().join("schema/runtime-scheduler-report.schema.json"))
            .expect("read runtime-scheduler-report.schema.json");
    let schema_json: serde_json::Value =
        serde_json::from_str(&schema_text).expect("parse schema JSON");
    assert_eq!(
        schema_json["properties"]["schema_version"]["const"],
        SCHEMA_VERSION
    );
}

#[test]
fn deterministic_seed_replays_identical_call_path_and_flips_winner_order() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile_harness(dir.path());

    let run_seed0_a = run_isolated_subprocess(
        &binary,
        "any_group_winner_race_and_join",
        0,
        "none",
        DEFAULT_BUDGET_MS,
    );
    let run_seed0_b = run_isolated_subprocess(
        &binary,
        "any_group_winner_race_and_join",
        0,
        "none",
        DEFAULT_BUDGET_MS,
    );
    let run_seed1 = run_isolated_subprocess(
        &binary,
        "any_group_winner_race_and_join",
        1,
        "none",
        DEFAULT_BUDGET_MS,
    );

    assert_eq!(run_seed0_a.outcome, "completed");
    assert_eq!(run_seed0_b.outcome, "completed");
    assert_eq!(run_seed1.outcome, "completed");

    // Same seed must replay the exact same completion winner order.
    let complete_events = |r: &ScheduleRunRecord| -> Vec<String> {
        r.call_path
            .iter()
            .filter(|e| {
                e.starts_with("notify_group_complete(") || e.starts_with("group_complete_done(")
            })
            .cloned()
            .collect()
    };
    assert_eq!(complete_events(&run_seed0_a), complete_events(&run_seed0_b));
    assert_ne!(
        complete_events(&run_seed0_a),
        complete_events(&run_seed1),
        "different seeds should deterministically flip which child wins"
    );

    // Seeded payload/result schedules should deterministically reproduce their
    // causal wait -> notify -> done events and seed-derived values.
    for (schedule, seed, expected_notify, expected_done) in [
        (
            "blocked_recv_woken_by_send",
            7_u64,
            "notify_chan_send(target=2,detail=47)",
            "chan_recv_done(target=2,detail=47)",
        ),
        (
            "blocked_recv_woken_by_send",
            42_u64,
            "notify_chan_send(target=2,detail=82)",
            "chan_recv_done(target=2,detail=82)",
        ),
        (
            "blocked_group_wait_woken_by_complete",
            3_u64,
            "notify_group_complete(target=4,detail=93)",
            "group_wait_done(target=4,detail=1)",
        ),
        (
            "blocked_group_wait_woken_by_complete",
            9_u64,
            "notify_group_complete(target=4,detail=99)",
            "group_wait_done(target=4,detail=1)",
        ),
    ] {
        let a = run_isolated_subprocess(&binary, schedule, seed, "none", DEFAULT_BUDGET_MS);
        let b = run_isolated_subprocess(&binary, schedule, seed, "none", DEFAULT_BUDGET_MS);
        assert_eq!(a.outcome, "completed");
        assert_eq!(b.outcome, "completed");
        for run in [&a, &b] {
            let pos_notify = run
                .call_path
                .iter()
                .position(|e| e == expected_notify)
                .unwrap_or_else(|| panic!("missing {expected_notify} in {:?}", run.call_path));
            let pos_done = run
                .call_path
                .iter()
                .position(|e| e == expected_done)
                .unwrap_or_else(|| panic!("missing {expected_done} in {:?}", run.call_path));
            assert!(
                pos_notify < pos_done,
                "expected {expected_notify} before {expected_done} in {:?}",
                run.call_path
            );
        }
    }
}

#[test]
fn stalled_fault_runs_preserve_partial_call_path_up_to_wait_point() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile_harness(dir.path());

    let stalled = run_isolated_subprocess(
        &binary,
        "blocked_recv_woken_by_cancel",
        1,
        "drop_cancel_chan_broadcast",
        400,
    );
    assert_eq!(stalled.outcome, "incomplete_execution");
    assert!(stalled.incomplete_execution);
    assert_eq!(stalled.termination_reason, "budget_exceeded");
    assert!(
        stalled
            .call_path
            .iter()
            .any(|e| e == "wait_chan_recv_enter(target=0,detail=0)"),
        "expected wait_chan_recv_enter in partial call_path: {:?}",
        stalled.call_path
    );
    assert!(
        stalled
            .call_path
            .iter()
            .any(|e| e == "group_cancel_start(target=1,detail=0)"),
        "expected group_cancel_start in partial call_path: {:?}",
        stalled.call_path
    );
    assert!(
        !stalled
            .call_path
            .iter()
            .any(|e| e.starts_with("wait_chan_recv_exit(") || e.starts_with("task_join_exit(")),
        "stalled run must not record wait_exit or join_exit: {:?}",
        stalled.call_path
    );
}

#[test]
fn fault_injection_is_surgical_and_harness_fails_closed_on_invalid_inputs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile_harness(dir.path());

    // Unrelated fault (drop_cancel_group_broadcast) must not disrupt a pure
    // channel send/recv schedule that never cancels a task group.
    let unrelated = run_isolated_subprocess(
        &binary,
        "blocked_recv_woken_by_send",
        1,
        "drop_cancel_group_broadcast",
        DEFAULT_BUDGET_MS,
    );
    assert_eq!(
        unrelated.outcome, "completed",
        "unrelated fault unexpectedly affected blocked_recv_woken_by_send: {unrelated:?}"
    );

    // Invalid schedule, fault, or seed must fail closed immediately.
    for args in [
        ["unknown_schedule", "1", "none"],
        ["blocked_recv_woken_by_send", "1", "unknown_fault"],
        ["blocked_recv_woken_by_send", "not_a_seed", "none"],
    ] {
        let out = Command::new(&binary)
            .args(args)
            .output()
            .expect("run harness with invalid args");
        assert!(
            !out.status.success(),
            "harness should fail closed for args {args:?}"
        );
    }
}
