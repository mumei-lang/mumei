#![cfg(unix)]

use mumei_core::wake_debt::{
    reconcile_trace, TracedWait, WaitPoint, WakeDebt, WakeSource, WAIT_TRACE_SCHEMA,
};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const DISABLED_WARNING: &str = "wait tracing is disabled";

fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn compile(dir: &Path, fixture: &str, flags: &[&str]) -> PathBuf {
    let binary = dir.join(fixture);
    let build = Command::new("cc")
        .args(["-std=c11", "-O2", "-Wall", "-Wextra", "-Werror", "-pthread"])
        .args(flags)
        .arg(repo_root().join("runtime/mumei_runtime.c"))
        .arg(repo_root().join(format!("tests/fixtures/{fixture}.c")))
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("compile runtime fixture");
    assert!(
        build.status.success(),
        "{fixture}: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    binary
}

fn run(binary: &Path, args: &[&str], trace: Option<&Path>) -> Output {
    let mut command = Command::new("timeout");
    command.arg("10s").arg(binary).args(args);
    command.env_remove("MUMEI_WAIT_TRACE");
    if let Some(path) = trace {
        command.env("MUMEI_WAIT_TRACE", path);
    }
    command.output().expect("run runtime fixture")
}

fn read_waits(path: &Path) -> Vec<TracedWait> {
    let trace = std::fs::read_to_string(path).expect("read wait trace");
    reconcile_trace(&trace).unwrap_or_else(|error| panic!("{error}\n{trace}"))
}

#[test]
fn production_runtime_traces_each_runtime_wait_invocation() {
    let dir = tempfile::tempdir().expect("tempdir");
    let harness = compile(
        dir.path(),
        "runtime_scheduler_harness",
        &["-DMUMEI_RUNTIME_TEST_HOOKS"],
    );
    use WaitPoint::{ChannelReceive, ChannelSend, GroupAny};
    use WakeSource::{ChannelFilled, CooperativeCancellation, WinnerPublished};
    for (schedule, point, target, source) in [
        (
            "blocked_recv_woken_by_send",
            ChannelReceive,
            2,
            ChannelFilled,
        ),
        (
            "blocked_recv_woken_by_cancel",
            ChannelReceive,
            0,
            CooperativeCancellation,
        ),
        (
            "nested_group_cancel_wakes_blocked_child",
            ChannelReceive,
            3,
            CooperativeCancellation,
        ),
        (
            "blocked_send_woken_by_cancel",
            ChannelSend,
            1,
            CooperativeCancellation,
        ),
        (
            "blocked_group_wait_woken_by_cancel",
            GroupAny,
            3,
            CooperativeCancellation,
        ),
        (
            "blocked_group_wait_woken_by_complete",
            GroupAny,
            4,
            WinnerPublished,
        ),
    ] {
        let path = dir.path().join(format!("{schedule}.jsonl"));
        let output = run(&harness, &[schedule, "1", "none"], Some(&path));
        assert!(output.status.success(), "{schedule}: {output:?}");
        let waits = read_waits(&path);
        let blocked: Vec<_> = waits
            .iter()
            .filter(|wait| wait.report.wake_debt != WakeDebt::NotIncurred)
            .collect();
        assert_eq!(blocked.len(), 1, "{schedule}: {waits:?}");
        assert_eq!(blocked[0].report.wait_point, point, "{schedule}");
        assert_eq!(blocked[0].target, target, "{schedule}");
        assert_eq!(
            blocked[0].report.wake_debt,
            WakeDebt::Discharged(source),
            "{schedule}"
        );
        assert!(
            waits.iter().all(|wait| wait.report.exit_source.is_some()),
            "{schedule}: {waits:?}"
        );
    }
}

#[test]
fn a_stalled_wait_leaves_outstanding_debt_in_the_trace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let harness = compile(
        dir.path(),
        "runtime_scheduler_harness",
        &["-DMUMEI_RUNTIME_TEST_HOOKS"],
    );
    let path = dir.path().join("stalled.jsonl");
    let mut child = Command::new(&harness)
        .args([
            "blocked_recv_woken_by_cancel",
            "1",
            "drop_cancel_chan_broadcast",
        ])
        .env("MUMEI_WAIT_TRACE", &path)
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("spawn stalled harness");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !std::fs::read_to_string(&path).is_ok_and(|trace| trace.contains("\"blocked\"")) {
        assert!(std::time::Instant::now() < deadline, "no blocked event");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    child.kill().expect("kill stalled harness");
    child.wait().expect("reap stalled harness");

    let waits = read_waits(&path);
    assert_eq!(waits.len(), 1, "{waits:?}");
    assert_eq!(waits[0].report.wake_debt, WakeDebt::Outstanding);
    assert_eq!(waits[0].report.exit_source, None);
}

#[test]
fn a_losing_receiver_keeps_one_debt_across_its_recheck() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile(dir.path(), "wait_trace_recheck", &[]);
    let path = dir.path().join("recheck.jsonl");
    let output = run(&binary, &[], Some(&path));
    assert!(output.status.success(), "{output:?}");

    let waits = read_waits(&path);
    let receives: Vec<_> = waits
        .iter()
        .filter(|wait| wait.report.wait_point == WaitPoint::ChannelReceive)
        .collect();
    assert_eq!(receives.len(), 2, "{waits:?}");
    for wait in &receives {
        assert_eq!(
            wait.report.wake_debt,
            WakeDebt::Discharged(WakeSource::ChannelFilled)
        );
    }
    assert!(receives
        .iter()
        .any(|wait| wait.report.rechecked_pending > 0));
    assert_eq!(waits.len(), 4, "two receives and two sends: {waits:?}");

    let trace = std::fs::read_to_string(&path).unwrap();
    assert!(!trace.contains("987654321"), "payload in trace:\n{trace}");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o077,
        0
    );
}

#[test]
fn tracing_is_off_by_default_and_unusable_paths_do_not_change_the_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile(dir.path(), "channel_recv_zero", &[]);
    let quiet = run(&binary, &[], None);
    assert!(quiet.status.success(), "{quiet:?}");
    assert!(quiet.stderr.is_empty(), "{quiet:?}");

    let empty = run(&binary, &[], Some(Path::new("")));
    assert!(empty.status.success(), "{empty:?}");
    assert!(empty.stderr.is_empty(), "{empty:?}");

    let fifo = dir.path().join("fifo");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let target = dir.path().join("target");
    std::fs::write(&target, "keep").unwrap();
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    for path in [
        link,
        dir.path().to_path_buf(),
        dir.path().join("missing/trace.jsonl"),
        PathBuf::from("/dev/null"),
        fifo,
    ] {
        let output = run(&binary, &[], Some(&path));
        assert!(output.status.success(), "{}: {output:?}", path.display());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(DISABLED_WARNING), "{stderr}");
        assert!(!stderr.contains(path.to_str().unwrap()), "{stderr}");
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    let written: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".jsonl"))
        .collect();
    assert!(written.is_empty(), "{written:?}");

    let path = dir.path().join("fast.jsonl");
    assert!(run(&binary, &[], Some(&path)).status.success());
    let trace = std::fs::read_to_string(&path).unwrap();
    assert!(trace.lines().all(|line| line.contains(WAIT_TRACE_SCHEMA)));
    for wait in read_waits(&path) {
        assert_eq!(wait.report.wake_debt, WakeDebt::NotIncurred);
    }
}

#[test]
fn a_closed_standard_stream_does_not_receive_the_trace_descriptor() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile(dir.path(), "channel_recv_cancelled", &[]);
    let path = dir.path().join("closed.jsonl");
    let status = Command::new("sh")
        .args(["-c", "exec \"$0\" 2>&-"])
        .arg(&binary)
        .env("MUMEI_WAIT_TRACE", &path)
        .status()
        .expect("run with stderr closed");
    assert!(status.success(), "{status:?}");
    assert!(!read_waits(&path).is_empty());
}

#[test]
fn a_file_size_limit_drops_trace_lines_instead_of_killing_the_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let binary = compile(dir.path(), "channel_recv_zero", &[]);
    let path = dir.path().join("limited.jsonl");
    let output = Command::new("sh")
        .args(["-c", "ulimit -f 0 && exec \"$0\""])
        .arg(&binary)
        .env("MUMEI_WAIT_TRACE", &path)
        .output()
        .expect("run with a file size limit");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::metadata(&path).expect("trace file").len(), 0);
}

#[test]
fn mumei_run_binaries_carry_the_wait_trace() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("main.mm");
    std::fs::write(
        &source,
        r#"
atom main()
requires: true;
ensures: result == 0;
body: {
    task_group:all {
        task { send(1, 7); 0 };
        task { let x = recv(1); 0 }
    };
    0
};
"#,
    )
    .unwrap();
    let path = dir.path().join("run.jsonl");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("run")
        .arg(&source)
        .current_dir(dir.path())
        .env("MUMEI_WAIT_TRACE", &path)
        .output()
        .expect("mumei run");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let waits = read_waits(&path);
    let points: Vec<_> = waits.iter().map(|wait| wait.report.wait_point).collect();
    assert!(points.contains(&WaitPoint::ChannelSend), "{waits:?}");
    assert!(points.contains(&WaitPoint::ChannelReceive), "{waits:?}");
    assert!(waits.iter().all(|wait| wait.report.exit_source.is_some()));
}
