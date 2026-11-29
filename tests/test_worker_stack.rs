//! Worker-thread memory footprint pins (post-#1557 hardening): the spawn
//! failure must be a loud diagnostic, never a silent exit, and the
//! reservation must be adjustable for memory-capped sandboxes.

use std::process::Command;

const PASSING: &str = r#"
atom a(x: i64) -> i64
    requires: x >= 0;
    ensures: result >= x;
    body: x + 1;
"#;

fn fixture_dir(tag: &str) -> std::path::PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mumei_stackpin_{tag}_{}_{}",
        std::process::id(),
        nonce
    ));
    std::fs::create_dir_all(&dir).expect("create fixture directory");
    std::fs::write(dir.join("input.mm"), PASSING).expect("write fixture");
    dir
}

/// An impossible stack reservation makes the spawn fail deterministically;
/// the CLI must say why on stderr instead of exiting silently.
#[test]
fn impossible_stack_reservation_fails_loudly() {
    let dir = fixture_dir("loud");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "input.mm", "--json"])
        .current_dir(&dir)
        .env("MUMEI_WORKER_STACK_SIZE", "109951162777600") // 100 TiB
        .output()
        .expect("run mumei");
    assert!(!output.status.success(), "the spawn must fail");
    assert_eq!(
        output.status.code(),
        Some(5),
        "the failure must be a controlled internal-error exit, not a signal: {:?}",
        output.status
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("cannot start the verification worker thread"),
        "stderr must name the failure: {stderr}"
    );
    assert!(
        stderr.contains("MUMEI_WORKER_STACK_SIZE"),
        "stderr must name the remedy knob: {stderr}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A reduced reservation still verifies ordinary atoms — the env var is
/// the documented escape hatch for memory-capped sandboxes.
#[test]
fn reduced_reservation_still_verifies_shallow_atoms() {
    let dir = fixture_dir("reduced");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "input.mm", "--json"])
        .current_dir(&dir)
        .env("MUMEI_WORKER_STACK_SIZE", "16777216") // 16 MiB
        .output()
        .expect("run mumei");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "verification must complete at a reduced reservation: {stdout}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// The mumei-demo sandbox regression shape: under a 256 MiB address-space
/// cap the default reservation cannot even spawn, while a reduced
/// reservation verifies to a verdict. This is the exact consumer failure
/// the env var exists for.
#[cfg(unix)]
#[test]
fn reduced_reservation_verifies_under_a_real_memory_cap() {
    use std::os::unix::process::CommandExt;

    fn run_capped(dir: &std::path::Path, stack_env: Option<&str>) -> std::process::Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
        cmd.args(["verify", "input.mm", "--json"]).current_dir(dir);
        if let Some(size) = stack_env {
            cmd.env("MUMEI_WORKER_STACK_SIZE", size);
        }
        unsafe {
            cmd.pre_exec(|| {
                let cap: libc::rlim_t = 256 * 1024 * 1024;
                let limit = libc::rlimit {
                    rlim_cur: cap,
                    rlim_max: libc::RLIM_INFINITY,
                };
                if libc::setrlimit(libc::RLIMIT_AS, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        cmd.output().expect("run mumei")
    }

    let dir = fixture_dir("capped");
    let default_output = run_capped(&dir, None);
    assert!(
        !default_output.status.success(),
        "the default reservation must fail to spawn under a 256 MiB cap"
    );
    let stderr = String::from_utf8_lossy(&default_output.stderr);
    assert!(
        stderr.contains("cannot start the verification worker thread"),
        "the failure must be diagnosed: {stderr}"
    );

    let reduced_output = run_capped(&dir, Some("16777216"));
    let stdout = String::from_utf8_lossy(&reduced_output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "a reduced reservation must verify under the same cap: {stdout}"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// A malformed override is ignored with a warning rather than crashing or
/// silently misconfiguring.
#[test]
fn malformed_stack_size_falls_back_to_default() {
    let dir = fixture_dir("malformed");
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(["verify", "input.mm", "--json"])
        .current_dir(&dir)
        .env("MUMEI_WORKER_STACK_SIZE", "lots")
        .output()
        .expect("run mumei");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("ignoring MUMEI_WORKER_STACK_SIZE"),
        "a malformed value must surface a warning: {stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("\"status\""),
        "verification must still complete on the default: {stdout}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
