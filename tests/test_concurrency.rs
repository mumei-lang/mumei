use std::process::Command;

static REPORT_DIR_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// Unique report dir per verify run: report.json defaults to the shared
// repo-root cwd, which concurrent `mumei` processes from other tests clobber.
fn unique_report_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_concurrency_report_{}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
        REPORT_DIR_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
    ));
    std::fs::create_dir_all(&dir).expect("create report dir");
    dir
}

fn write_fixture(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_concurrency_test_{}_{}",
        name,
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale concurrency fixture dir");
    }
    std::fs::create_dir_all(&dir).expect("create concurrency fixture dir");
    let path = dir.join("main.mm");
    std::fs::write(&path, source).expect("write concurrency fixture");
    path
}

#[test]
fn runtime_channel_recv_zero_and_cancelled_have_the_same_value_but_different_status() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().expect("runtime fixture build directory");
    for (fixture, cancelled) in [
        ("channel_recv_zero", false),
        ("channel_recv_cancelled", true),
    ] {
        let binary = dir.path().join(fixture);
        let build = Command::new("cc")
            .args(["-std=c11", "-pthread"])
            .arg(root.join("runtime/mumei_runtime.c"))
            .arg(root.join(format!("tests/fixtures/{fixture}.c")))
            .arg("-o")
            .arg(&binary)
            .output()
            .expect("compile runtime fixture");
        assert!(
            build.status.success(),
            "{fixture}: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        let run = Command::new("timeout")
            .arg("5s")
            .arg(&binary)
            .output()
            .expect("run runtime fixture");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(run.status.success(), "{fixture}: {}\n{stderr}", run.status);
        assert_eq!(
            stderr.contains("cancelled before a value arrived; returning 0"),
            cancelled,
            "{fixture}"
        );
    }
}

#[test]
fn native_channel_recv_cancellation_lint() {
    let cases = [
        ("direct", "recv(0) + 1", true),
        ("alias", "let x = recv(0); let y = x; y + 1", true),
        ("payload_is_zero", "let x = recv(0); if x == 0 { 1 } else { x }", true),
        ("discarded", "recv(0); 1", false),
        ("overwritten", "let x = recv(0); x = 3; x", false),
        ("guarded", "let x = recv(0); if __mumei_task_group_should_cancel_current() == 0 { x } else { 1 }", false),
        ("guarded_else", "let x = recv(0); if __mumei_task_group_should_cancel_current() != 0 { 1 } else { x }", false),
        ("guarded_with_one", "let x = recv(0); if 1 == __mumei_task_group_should_cancel_current() { 1 } else { x }", false),
        ("guarded_short_circuit", "let x = recv(0); if __mumei_task_group_should_cancel_current() == 0 && x > 0 { x } else { 1 }", false),
        ("unguarded_short_circuit_else", "let x = recv(0); if __mumei_task_group_should_cancel_current() == 0 && x > 0 { 1 } else { x }", true),
        ("guarded_short_circuit_or", "let x = recv(0); if __mumei_task_group_should_cancel_current() != 0 || x > 0 { 1 } else { x }", false),
        ("guarded_with_ordering", "let x = recv(0); if __mumei_task_group_should_cancel_current() > 0 { 1 } else { x }", false),
        ("guarded_with_match", "let x = recv(0); match __mumei_task_group_should_cancel_current() { 0 => x, _ => 1 }", false),
        ("stale_match_poll", "let status = __mumei_task_group_should_cancel_current(); let x = recv(0); match status { 0 => x, _ => 1 }", true),
        ("unguarded_match_arm", "let x = recv(0); match __mumei_task_group_should_cancel_current() { 0 => 1, _ => x }", true),
        ("cancelled_with_one", "let x = recv(0); if __mumei_task_group_should_cancel_current() == 1 { x } else { 1 }", true),
        ("cancelled_arm", "let x = recv(0); if __mumei_task_group_should_cancel_current() != 0 { x } else { 1 }", true),
        ("stale_poll", "let cancelled = __mumei_task_group_should_cancel_current(); let x = recv(0); if cancelled == 0 { x } else { 1 }", true),
        ("ignored_poll", "let x = recv(0); __mumei_task_group_should_cancel_current(); x", true),
        ("later_receive", "let x = recv(0); if __mumei_task_group_should_cancel_current() == 0 { x + recv(1) } else { 1 }", true),
        ("unsafe_merge", "let x = recv(0); let y = if __mumei_task_group_should_cancel_current() != 0 { x } else { 1 }; y + 1", true),
        ("dead_receive", "if 1 == 0 { recv(0) + 1 } else { 1 }", false),
        ("live_receive", "if 1 == 1 { recv(0) + 1 } else { 1 }", true),
        ("dead_use", "let x = recv(0); if 1 == 0 { x + 1 } else { 1 }", false),
        ("nested_branch_merge", "let x = if 1 == 1 { recv(0) } else { 1 }; x + 1", true),
        ("loop_body", "let x = recv(0); let i = 0; while i < 1 invariant: i >= 0 { send(1, x); i = i + 1; }; 1", false),
        ("loop_receive", "let i = 0; while i < 1 invariant: i >= 0 { let x = recv(0); send(1, x); i = i + 1; }; 1", true),
        ("after_loop", "let x = recv(0); let i = 0; while i < 1 invariant: i >= 0 { i = i + 1; }; x", true),
    ];
    let mut source = r#"
extern "C" {
    fn __mumei_task_group_should_cancel_current() -> i64
        requires: true;
        ensures: true;
}

trusted atom outside_group() -> i64
requires: true;
ensures: true;
body: { recv(0) };

trusted atom standalone_task() -> i64
requires: true;
ensures: true;
body: { task { recv(0) + 1 } };

trusted atom all_group() -> i64
requires: true;
ensures: true;
body: { task_group:all { task { recv(0) + 1 }; task { 7 } } };

trusted atom helper_receive() -> i64
requires: true;
ensures: true;
body: { task_group:any { task { outside_group() }; task { 7 } } };

struct Point { x: i64, y: i64 }

trusted atom boxed_receive(ch: chan<Point>) -> i64
requires: true;
ensures: true;
body: { task_group:any { task { let x = recv(ch); x.y }; task { 7 } } };
"#
    .to_string();
    for (name, body, _) in cases {
        source.push_str(&format!(
            "trusted atom {name}() -> i64\nrequires: true;\nensures: true;\n\
             body: {{ task_group:any {{ task {{ {body} }}; task {{ 7 }} }} }};\n"
        ));
    }
    let fixture = write_fixture("channel_recv_cancellation_lint", &source);
    let dir = fixture.parent().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("build")
        .arg(&fixture)
        .args(["--emit", "llvm-ir"])
        .current_dir(dir)
        .output()
        .expect("build cancellation lint fixture");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "lint must not fail the build\n{}\n{stderr}",
        String::from_utf8_lossy(&output.stdout)
    );
    let mut actual: Vec<_> = stderr
        .lines()
        .filter_map(|line| {
            let warning = line.strip_prefix("warning: [unchecked-cancelled-recv] in ")?;
            Some(warning.split_once(':')?.0)
        })
        .collect();
    actual.sort_unstable();
    let mut expected: Vec<_> = cases
        .into_iter()
        .filter_map(|(name, _, warn)| warn.then_some(name))
        .collect();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{stderr}");
    let boxed_ir = std::fs::read_to_string(dir.join("katana_boxed_receive.ll"))
        .expect("read boxed receive IR");
    assert!(boxed_ir.contains("payload_unbox_is_null"), "{boxed_ir}");
    std::fs::remove_dir_all(dir).expect("remove cancellation lint fixture");
}

// Regression tests for the non-i64 task-capture bug: before the fix,
// `emit_task_spawn_only` only marshalled i64 captures and silently dropped
// every other type, so a captured struct became a zeroed value in the spawned
// thread (its fields were then "not found" / read as zero). These fixtures
// capture an aggregate (`struct`) value into a spawned task and return a field
// from inside the task body — which only yields the expected value if the whole
// captured value is round-tripped through the pthread args struct with its own
// LLVM type. They fail on `develop` (capture dropped -> field not found) and
// pass after the fix.
//
// Scalar (i64/f64) captures are constant-folded before capture analysis, so a
// standalone scalar never reaches the drop path; aggregates are the smallest
// value that genuinely exercises the generalized marshalling here.

#[test]
fn task_spawn_captures_struct_first_field_into_thread_wrapper() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_spawn_capture_struct_first",
        r#"
struct Point { x: i64, y: i64 }

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = Point { x: 7, y: 0 };
    task { p.x }
};
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run struct capture fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "task spawn should preserve captured struct's first field in the pthread wrapper\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

#[test]
fn task_spawn_captures_struct_second_field_into_thread_wrapper() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_spawn_capture_struct_second",
        r#"
struct Pair { a: i64, b: i64 }

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = Pair { a: 0, b: 7 };
    task { p.b }
};
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run struct capture fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "task spawn should preserve captured struct's non-leading field (offset survives) in the pthread wrapper\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

#[test]
fn task_group_any_cancels_blocked_sibling_after_first_completion() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");

    let output = Command::new("timeout")
        .arg("5s")
        .arg(bin)
        .arg("run")
        .arg("tests/test_task_group_any.mm")
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run task_group:any fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "task_group:any should return the first completed child and cancel the blocked recv child\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Mumei Run: verify"));
    assert!(stdout.contains("Running"));
}

#[test]
fn task_group_any_rejects_postcondition_that_only_later_child_satisfies() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_group_any_verifier_result",
        r#"
atom main()
requires: true;
ensures: result == 9;
body: {
    task_group:any {
        task { 7 };
        task {
            recv(0);
            9
        }
    }
};
"#,
    );

    let report_dir = unique_report_dir();
    let output = Command::new(bin)
        .arg("verify")
        .arg("--report-dir")
        .arg(&report_dir)
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to verify task_group:any fixture: {err}"));
    let _ = std::fs::remove_dir_all(&report_dir);

    assert!(
        !output.status.success(),
        "task_group:any verification must reject a postcondition that does not hold for every possible winning child\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

#[test]
fn task_group_any_cancels_cpu_loop_sibling_after_first_completion() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_group_any_cpu_loop_cancel",
        r#"
trusted atom main()
requires: true;
ensures: true;
body: {
    task_group:any {
        task { 7 };
        task {
            let i = 0;
            while i < 1000000000000
            invariant: i >= 0
            decreases: 1000000000000 - i
            {
                i = i + 1;
            };
            9
        }
    }
};
"#,
    );

    let output = Command::new("timeout")
        .arg("5s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run task_group:any CPU-loop fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "task_group:any should return the first completed child and cooperatively cancel the CPU-loop sibling before timeout\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

#[test]
fn task_group_any_outer_cancel_reaches_nested_task_group() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_group_any_nested_cancel",
        r#"
trusted atom main()
requires: true;
ensures: true;
body: {
    task_group:any {
        task { 7 };
        task {
            task_group:any {
                task { recv(0) }
            }
        }
    }
};
"#,
    );

    let output = Command::new("timeout")
        .arg("5s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run nested task_group:any fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "outer task_group:any cancellation should propagate through nested task_group:any and avoid hanging on inner recv\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

#[test]
fn task_group_any_nested_leave_restores_outer_cancel_scope() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_group_any_nested_leave_scope",
        r#"
trusted atom main()
requires: true;
ensures: true;
body: {
    task_group:any {
        task { 7 };
        task {
            task_group:any {
                task { recv(0) }
            };
            let i = 0;
            while i < 1000000000000
            invariant: i >= 0
            decreases: 1000000000000 - i
            {
                i = i + 1;
            };
            9
        }
    }
};
"#,
    );

    let output = Command::new("timeout")
        .arg("5s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run nested task_group:any scope fixture: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "task_group:any cancellation should still be visible after leaving a nested group\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
}

// ---------------------------------------------------------------------------
// Structured concurrency ownership (Phase 1h-2)
// ---------------------------------------------------------------------------
// MIR move analysis flattens a `task_group` into a sequential chain of child
// bodies, so it models neither concurrent interleaving nor `task_group:any`
// cancellation. These fixtures pin the AST-level ownership pass that covers
// the patterns beyond `task_group:any` winner cancellation.

fn verify_fixture(name: &str, source: &str) -> std::process::Output {
    verify_fixture_with_flags(name, source, &[])
}

fn verify_fixture_with_flags(name: &str, source: &str, flags: &[&str]) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(name, source);
    let report_dir = unique_report_dir();
    let output = Command::new(bin)
        .arg("verify")
        .args(flags)
        .arg("--report-dir")
        .arg(&report_dir)
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to verify fixture {name}: {err}"));
    let _ = std::fs::remove_dir_all(&report_dir);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
    output
}

fn assert_rejected(output: &std::process::Output, expected_fragment: &str, context: &str) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "{context}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    let combined = format!("{stdout}{stderr}");
    // Diagnostics are wrapped by miette, so match on a short fragment.
    assert!(
        combined.contains(expected_fragment),
        "expected diagnostic containing {expected_fragment:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn task_exit_checks_each_clause_independently() {
    let cases = [
        (
            "both",
            "draft == n + 1",
            "draft >= 0",
            ", draft == n + 1",
            None,
        ),
        (
            "normal",
            "draft == n",
            "draft >= 0",
            ", true",
            Some("task_exit normal postcondition failed"),
        ),
        (
            "recovery",
            "true",
            "draft < 0",
            ", true",
            Some("task_exit recovery invariant failed"),
        ),
        (
            "cancelled",
            "true",
            "draft >= 0",
            ", draft == n",
            Some("task_exit cancellation postcondition failed"),
        ),
        (
            "non_bool",
            "true",
            "draft >= 0",
            ", draft",
            Some("task_exit cancellation postcondition must be boolean"),
        ),
        (
            "payload_cancelled",
            "true",
            "draft >= 0",
            ", payload == 0",
            Some("task_exit cancellation postcondition must be a scalar predicate"),
        ),
        ("omitted", "draft == n + 1", "draft >= 0", "", None),
        (
            "explicit_true",
            "draft == n + 1",
            "draft >= 0",
            ", true",
            None,
        ),
    ];
    for (name, normal, recovery, cancelled, rejection) in cases {
        let source = format!(
            r#"
atom check(n: i64) -> i64
requires: n >= 0 && n < 100;
ensures: result == n + 1;
body: {{
    task_group:any {{
        task {{
            let draft = n + 1;
            let payload = recv(0);
            task_exit(draft, {normal}, {recovery}{cancelled})
        }}
    }}
}};
"#,
        );
        let output = verify_fixture(&format!("task_exit_{name}"), &source);
        if let Some(diagnostic) = rejection {
            assert_rejected(&output, diagnostic, name);
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{name}\n{stdout}\n{stderr}");
            assert_eq!(
                stderr.contains("cancellation postcondition: unspecified"),
                name == "omitted"
            );
        }
    }
}

#[test]
fn task_exit_uses_local_integer_types_without_leaking_to_siblings() {
    for (case, signed_condition, diagnostic) in [
        ("signed", "n < 0", None),
        (
            "unsigned",
            "n > 0",
            Some("task_exit normal postcondition failed"),
        ),
    ] {
        let source = format!(
            r#"
atom check(n: u64) -> i64
requires: n > 0;
ensures: result == 0;
body: {{
    task_group:any {{
        task {{
            let n = 0 - 1;
            task_exit(0, {signed_condition}, n < 0, n < 0)
        }};
        task {{ if n > 0 {{ 0 }} else {{ 1 }} }}
    }}
}};
"#
        );
        let output = verify_fixture(&format!("task_exit_shadow_{case}"), &source);
        if let Some(diagnostic) = diagnostic {
            assert_rejected(&output, diagnostic, case);
        } else {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[test]
fn task_exit_overflow_flag_checks_executable_arithmetic_only() {
    for (case, prefix, value, diagnostic) in [
        ("proof_only", "", "n", None),
        (
            "prefix",
            "let draft = n + 1;",
            "draft",
            Some("Integer arithmetic may overflow i64"),
        ),
        (
            "result",
            "",
            "n + 1",
            Some("Integer arithmetic may overflow i64"),
        ),
    ] {
        let source = format!(
            r#"
atom check(n: i64) -> i64
requires: true;
ensures: true;
body: {{
    task_group:any {{
        task {{
            {prefix}
            task_exit({value}, n + 1 > n, n + 1 > n, n + 1 > n)
        }}
    }}
}};
"#
        );
        let output = verify_fixture_with_flags(
            &format!("task_exit_overflow_{case}"),
            &source,
            &["--check-i64-overflow"],
        );
        if let Some(diagnostic) = diagnostic {
            assert_rejected(&output, diagnostic, case);
        } else {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[test]
fn task_exit_overflow_flag_checks_the_wider_result_operand() {
    for (order, value) in [("narrow_first", "copy + b"), ("wide_first", "b + copy")] {
        for (b, rejected) in [(i64::MAX - 1, false), (i64::MAX, true)] {
            let source = format!(
                r#"
atom check(a: u8, b: i64) -> i64
requires: a == 1 && b == {b};
ensures: result == a + b;
body: {{
    task_group:any {{
        task {{
            let copy = a;
            task_exit({value}, true, true, true)
        }}
    }}
}};
"#,
            );
            let case = format!("task_exit_mixed_width_{order}_{b}");
            let output = verify_fixture_with_flags(&case, &source, &["--check-i64-overflow"]);
            if rejected {
                assert_rejected(&output, "Integer arithmetic may overflow i64", &case);
            } else {
                assert!(output.status.success(), "{case}: {output:?}");
            }
        }
    }
}

#[test]
fn task_exit_rejects_unmodelled_placement_and_mutation() {
    let cases = [
        (
            "outside",
            "task_exit(n, true, true, true)",
            "task_exit must be the final expression",
        ),
        (
            "all",
            "task_group:all { task { task_exit(n, true, true, true) } }",
            "task_exit must be the final expression",
        ),
        (
            "nonterminal",
            "task_group:any { task { task_exit(n, true, true, true); n } }",
            "task_exit must be the final expression",
        ),
        (
            "write",
            "task_group:any { task { n = 1; task_exit(n, true, true, true) } }",
            "task_exit requires local scalar let bindings",
        ),
        (
            "arity",
            "task_group:any { task { task_exit(n, true) } }",
            "task_exit expects",
        ),
    ];
    for (name, body, diagnostic) in cases {
        let source = format!(
            "atom check(n: i64) -> i64\nrequires: true;\nensures: result == result;\nbody: {{ {body} }};"
        );
        assert_rejected(
            &verify_fixture(&format!("task_exit_{name}"), &source),
            diagnostic,
            name,
        );
    }
}

#[test]
fn native_task_exit_copy_and_commit_uses_only_the_winner() {
    for (name, setup, children, expected) in [
        ("cancel", "", "task { task_exit(7, true, true, true) };", 7),
        ("receive_zero", "send(0, 0);", "", 10),
    ] {
        let source = format!(
            r#"
atom main() -> i64
requires: true;
ensures: true;
body: {{
    {setup}
    let committed = 3;
    let winner = if true {{
        task_group:any {{
            {children}
            task {{
                let draft = 10;
                let payload = recv(0);
                task_exit(draft + payload, draft == 10 && payload == payload, draft >= 0, draft == 10)
            }}
        }}
    }} else {{ 0 }};
    committed = winner;
    committed
}};
"#,
        );
        let fixture = write_fixture(&format!("task_exit_{name}"), &source);
        let output = Command::new("timeout")
            .arg("10s")
            .arg(env!("CARGO_BIN_EXE_mumei"))
            .arg("run")
            .arg(&fixture)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run task exit fixture");
        std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove fixture");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{name}\n{stdout}\n{stderr}"
        );
        assert!(!stderr.contains("[unchecked-cancelled-recv]"), "{stderr}");
    }
}

#[test]
fn task_exit_cancel_edge_does_not_publish_a_result() {
    let ir = emit_atom_ir(
        "task_exit_cancel_edge",
        r#"
atom checkpoint() -> i64
requires: true;
ensures: true;
body: {
    task_group:any {
        task {
            let payload = recv(0);
            task_exit(payload + 1, payload == payload, true, true)
        }
    }
};
"#,
        "checkpoint",
    );
    let (_, checkpoint) = ir.split_once("task_exit_poll = call").expect(&ir);
    let (branch, edges) = checkpoint.split_once("\ntask_exit_cancel:").expect(&ir);
    let (cancel, normal) = edges.split_once("\ntask_exit_normal:").expect(&ir);
    assert!(
        branch.contains("label %task_exit_cancel, label %task_exit_normal"),
        "{branch}"
    );
    assert!(
        cancel.contains("call void @__mumei_task_group_leave()"),
        "{cancel}"
    );
    assert!(cancel.contains("ret ptr null"), "{cancel}");
    assert!(
        !cancel.contains("store") && !cancel.contains("@__mumei_task_group_complete"),
        "{cancel}"
    );
    assert!(
        normal.contains("add i64") && normal.contains("call i64 @__mumei_task_group_complete"),
        "{normal}"
    );
}

const CONSUMING_ATOM: &str = r#"
atom take_buffer(buf: [i64])
requires: len(buf) >= 0;
consume buf;
ensures: result >= 0;
body: len(buf);
"#;

#[test]
fn task_group_all_rejects_concurrent_double_move_of_capture() {
    let source = format!(
        "{CONSUMING_ATOM}
atom move_buffer_into_two_tasks(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ take_buffer(buf) }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_all_concurrent_double_move", &source);
    assert_rejected(
        &output,
        "concurrent sibling tasks",
        "the same buffer consumed by two concurrent children must be rejected",
    );
}

#[test]
fn task_group_all_rejects_move_while_sibling_still_reads_capture() {
    let source = format!(
        "{CONSUMING_ATOM}
atom move_while_sibling_reads(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ len(buf) }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_all_move_while_sibling_reads", &source);
    assert_rejected(
        &output,
        "while concurrent sibling",
        "moving a capture a sibling still reads must be rejected",
    );
}

#[test]
fn task_group_all_rejects_unsynchronised_shared_write() {
    let output = verify_fixture(
        "task_group_all_shared_write_race",
        r#"
atom race_on_shared_counter(n: i64)
requires: n >= 0 && n <= 100;
ensures: result >= 0;
body: {
    let counter = n;
    task_group:all {
        task {
            counter = counter + 1;
            counter
        };
        task {
            counter = counter + 2;
            counter
        }
    }
};
"#,
    );
    assert_rejected(
        &output,
        "data race",
        "two siblings writing the same capture must be rejected",
    );
}

#[test]
fn task_group_rejects_parent_use_after_child_moved_capture() {
    let source = format!(
        "{CONSUMING_ATOM}
atom read_buffer_after_task_moved_it(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ 0 }}
    }};
    len(buf)
}};
"
    );
    let output = verify_fixture("task_group_use_after_concurrent_move", &source);
    assert_rejected(
        &output,
        "moved into a child task",
        "reading a value a child consumed must be rejected",
    );
}

#[test]
fn task_group_any_rejects_parent_read_of_cancellable_write() {
    let output = verify_fixture(
        "task_group_any_cancel_dependent_read",
        r#"
atom read_cancellable_write(n: i64)
requires: n >= 0 && n <= 100;
ensures: result >= 0;
body: {
    let total = n;
    task_group:any {
        task {
            total = total + 1;
            total
        };
        task { n }
    };
    total
};
"#,
    );
    assert_rejected(
        &output,
        "cancellation-dependent value",
        "a value a cancelled child may never have written must be rejected",
    );
}

#[test]
fn task_group_accepts_shared_reads_local_writes_and_single_move() {
    let source = format!(
        "{CONSUMING_ATOM}
atom read_shared_capture_in_siblings(a: i64, b: i64)
requires: a >= 0 && b >= 0;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ a + b }};
        task {{ a + b }}
    }}
}};

atom per_task_local_writes(n: i64)
requires: n >= 0 && n <= 100;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{
            let acc = n;
            acc = acc + 1;
            acc
        }};
        task {{
            let acc = n;
            acc = acc + 2;
            acc
        }}
    }}
}};

atom move_buffer_into_single_task(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ 0 }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_ownership_positive", &source);
    assert!(
        output.status.success(),
        "safe concurrent captures must keep verifying\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn concurrency_ownership_violation_is_not_a_lean_escalation_candidate() {
    // Ownership violations are decided syntactically: they must fail hard and
    // never become a Z3 `unknown` that the Lean bridge could promote to
    // `lean_verified`.
    let source = format!(
        "{CONSUMING_ATOM}
atom move_buffer_into_two_tasks(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ take_buffer(buf) }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_ownership_no_lean_escalation", &source);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success());
    assert!(
        combined.contains("0 Lean escalation candidate(s)"),
        "ownership violations must not be escalated to Lean\n{combined}"
    );
    assert!(
        !combined.contains("lean_verified"),
        "ownership violations must never be promoted to lean_verified\n{combined}"
    );
}

const CONSUMING_STRUCT_ATOM: &str = r#"
struct Point { x: i64, y: i64 }

atom take_point(p: Point)
requires: p.x >= 0;
consume p;
ensures: result >= 0;
body: p.x;
"#;

#[test]
fn task_group_rejects_concurrent_double_move_of_struct_capture() {
    let source = format!(
        "{CONSUMING_STRUCT_ATOM}
atom move_point_into_two_tasks(p: Point)
requires: p.x >= 0;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_point(p) }};
        task {{ take_point(p) }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_struct_double_move", &source);
    assert_rejected(
        &output,
        "concurrent double move",
        "a struct capture consumed by two sibling tasks must be rejected",
    );
}

#[test]
fn task_group_accepts_shared_reads_of_struct_capture() {
    let source = format!(
        "{CONSUMING_STRUCT_ATOM}
atom read_point_in_siblings(p: Point)
requires: p.x >= 0 && p.y >= 0;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ p.x }};
        task {{ p.y }}
    }}
}};
"
    );
    let output = verify_fixture("task_group_struct_shared_reads", &source);
    assert!(
        output.status.success(),
        "read-only struct captures must keep verifying\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn json_output_reports_ownership_failure_reason_in_diagnostics() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let source = format!(
        "{CONSUMING_ATOM}
atom move_buffer_into_two_tasks(buf: [i64])
requires: len(buf) >= 1;
ensures: result >= 0;
body: {{
    task_group:all {{
        task {{ take_buffer(buf) }};
        task {{ take_buffer(buf) }}
    }}
}};
"
    );
    let fixture = write_fixture("task_group_ownership_json", &source);
    let report_dir = unique_report_dir();
    let output = Command::new(bin)
        .arg("verify")
        .arg("--report-dir")
        .arg(&report_dir)
        .arg(&fixture)
        .arg("--json")
        .current_dir(manifest_dir)
        .output()
        .expect("failed to run verify --json");
    let _ = std::fs::remove_dir_all(&report_dir);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find('{')
        .unwrap_or_else(|| panic!("no JSON in:\n{stdout}"));
    let payload: serde_json::Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json emits valid JSON");

    assert_eq!(payload["status"], "failed");
    let diagnostics = payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .clone();
    let failure = diagnostics
        .iter()
        .find(|d| d["atom"] == "move_buffer_into_two_tasks")
        .unwrap_or_else(|| panic!("no failure diagnostic in:\n{payload:#}"));
    assert_eq!(failure["severity"], "error");
    assert_eq!(failure["code"], "failed");
    assert!(
        failure["message"]
            .as_str()
            .unwrap_or_default()
            .contains("concurrent double move"),
        "failure diagnostic must carry the rejection reason: {payload:#}"
    );
}

#[test]
fn json_diagnostics_keep_one_entry_per_failing_atom_with_identical_messages() {
    // Regression: diagnostics were de-duplicated by message only, so two atoms
    // failing with the same rendered first line collapsed into one entry.
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "verify_json_duplicate_messages",
        r#"
atom f1(x: i64)
requires: x >= 0;
ensures: result > x;
body: x;

atom f2(x: i64)
requires: x >= 0;
ensures: result > x;
body: x;
"#,
    );
    let report_dir = unique_report_dir();
    let output = Command::new(bin)
        .arg("verify")
        .arg("--report-dir")
        .arg(&report_dir)
        .arg(&fixture)
        .arg("--json")
        .current_dir(manifest_dir)
        .output()
        .expect("failed to run verify --json");
    let _ = std::fs::remove_dir_all(&report_dir);
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let json_start = stdout
        .find('{')
        .unwrap_or_else(|| panic!("no JSON in:\n{stdout}"));
    let payload: serde_json::Value =
        serde_json::from_str(&stdout[json_start..]).expect("verify --json emits valid JSON");
    let diagnostics = payload["diagnostics"]
        .as_array()
        .expect("diagnostics array")
        .clone();

    for atom in ["f1", "f2"] {
        assert!(
            diagnostics
                .iter()
                .any(|d| d["atom"] == atom && d["code"] == "failed"),
            "missing failure diagnostic for `{atom}`: {payload:#}"
        );
    }
    // Every entry is an object with the same field set, including legacy string
    // diagnostics merged in from report.json.
    for diagnostic in &diagnostics {
        assert!(
            diagnostic["message"].is_string() && diagnostic["code"].is_string(),
            "diagnostics entries must be objects: {payload:#}"
        );
    }
}

// ---------------------------------------------------------------------------
// P25 — polymorphic `chan<T>` payload marshalling and array element storage
// capture in task bodies.
//
// The runtime channel slot stays `int64_t`, so a non-i64 payload has to be
// bit-preserved into it by codegen. Before P25, `send` collapsed every
// non-integer value to `i64 0` and `recv` always produced a raw i64, and a
// task body was compiled with an empty array map so `arr[i]` inside a task had
// no backing storage.

/// Emit LLVM IR for `source` and return the module of atom `atom`.
fn emit_atom_ir(name: &str, source: &str, atom: &str) -> String {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let fixture = write_fixture(name, source);
    let dir = fixture.parent().unwrap().to_path_buf();
    let output = Command::new(bin)
        .arg("build")
        .arg(&fixture)
        .arg("--emit")
        .arg("llvm-ir")
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to build fixture {name}: {err}"));
    assert!(
        output.status.success(),
        "build of {name} failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let ir = std::fs::read_to_string(dir.join(format!("katana_{atom}.ll")))
        .unwrap_or_else(|err| panic!("no emitted IR for atom {atom}: {err}"));
    std::fs::remove_dir_all(&dir).expect("remove concurrency fixture dir");
    ir
}

#[test]
fn chan_f64_payload_round_trips_through_the_runtime_i64_slot() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "chan_f64_round_trip",
        r#"
trusted atom relay(ch: chan<f64>, x: f64) -> f64
requires: true;
ensures: true;
body: {
    send(ch, x);
    recv(ch)
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let got = relay(0, 2.5);
    if got == 2.5 { 7 } else { 0 }
};
"#,
    );
    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run chan<f64> fixture: {err}"));
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");

    assert_eq!(
        output.status.code(),
        Some(7),
        "an f64 payload must survive the channel's i64 slot\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn chan_f64_send_and_recv_bitcast_the_payload() {
    let ir = emit_atom_ir(
        "chan_f64_ir",
        r#"
trusted atom relay(ch: chan<f64>, x: f64) -> f64
requires: true;
ensures: true;
body: {
    send(ch, x);
    recv(ch)
};
"#,
        "relay",
    );
    assert!(
        ir.contains("bitcast double") && ir.contains("void @__mumei_chan_send"),
        "`send` must bitcast the f64 payload into the i64 slot\n{ir}"
    );
    assert!(
        ir.contains("call i64 @__mumei_chan_recv") && ir.contains("bitcast i64"),
        "`recv` must bitcast the i64 slot back to double\n{ir}"
    );
    assert!(
        !ir.contains("@__mumei_chan_send(i64 %0, i64 0)"),
        "the payload must not be collapsed to a zero constant\n{ir}"
    );
}

#[test]
fn chan_str_send_and_recv_marshal_the_payload_pointer() {
    let ir = emit_atom_ir(
        "chan_str_ir",
        r#"
trusted atom relay(ch: chan<Str>, s: Str) -> Str
requires: true;
ensures: true;
body: {
    send(ch, s);
    recv(ch)
};
"#,
        "relay",
    );
    assert!(
        ir.contains("ptrtoint ptr") && ir.contains("void @__mumei_chan_send"),
        "`send` must carry a Str payload through `ptrtoint`\n{ir}"
    );
    assert!(
        ir.contains("call i64 @__mumei_chan_recv") && ir.contains("inttoptr i64"),
        "`recv` must restore a Str payload through `inttoptr`\n{ir}"
    );
    assert!(
        ir.contains("define ptr @relay"),
        "`recv` on a `chan<Str>` must be typed as the declared payload\n{ir}"
    );
}

#[test]
fn task_body_reads_captured_parent_array_element_storage() {
    let ir = emit_atom_ir(
        "task_array_capture_ir",
        r#"
trusted atom sum_head(arr: [i64]) -> i64
requires: true;
ensures: true;
body: {
    task { arr[0] + arr[1] }
};
"#,
        "sum_head",
    );
    // Parent stores both halves of the fat pointer into the pthread args struct.
    assert!(
        ir.contains("task_arg_arr_len_ptr") && ir.contains("task_arg_arr_data_ptr"),
        "the array's (len, data) pair must be marshalled into the task args struct\n{ir}"
    );
    // The wrapper reloads them and indexes the parent's element storage.
    assert!(
        ir.contains("task_capture_arr_len") && ir.contains("task_capture_arr_data"),
        "the task wrapper must reload the captured array fat pointer\n{ir}"
    );
    assert!(
        ir.contains("getelementptr i64, ptr %task_capture_arr_data"),
        "the task body must index the captured parent element storage\n{ir}"
    );
}

#[test]
fn task_body_reads_a_field_of_a_captured_struct_parameter() {
    let ir = emit_atom_ir(
        "task_struct_field_capture_ir",
        r#"
struct Point { x: i64, y: i64 }

trusted atom read_x(p: Point) -> i64
requires: true;
ensures: true;
body: {
    task { p.x }
};
"#,
        "read_x",
    );
    assert!(
        ir.contains("define i64 @read_x({ i64, i64 }"),
        "a struct parameter must keep its struct layout instead of collapsing to i64\n{ir}"
    );
    assert!(
        ir.contains("extractvalue { i64, i64 }"),
        "the task body must extract the captured struct's field\n{ir}"
    );
}

#[test]
fn chan_f64_send_converts_an_integer_payload_to_the_declared_type() {
    // A payload whose type differs from the channel's declared `T` must be
    // converted to `T` before it is bit-preserved into the runtime slot —
    // otherwise `recv` reinterprets the integer's bit pattern as a double.
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "chan_f64_int_payload",
        r#"
trusted atom relay(ch: chan<f64>, x: i64) -> f64
requires: true;
ensures: true;
body: {
    send(ch, x);
    recv(ch)
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let got = relay(0, 3);
    if got == 3.0 { 7 } else { 0 }
};
"#,
    );
    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run chan<f64> int-payload fixture: {err}"));
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");

    assert_eq!(
        output.status.code(),
        Some(7),
        "an integer payload on a `chan<f64>` must arrive as the same number, not as reinterpreted bits\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn assert_fixture_exits_with_7(name: &str, source: &str, what: &str) {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(name, source);
    let output = Command::new("timeout")
        .arg("20s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run {what} fixture: {err}"));
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
    assert_eq!(
        output.status.code(),
        Some(7),
        "{what}\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn chan_send_boxes_a_by_value_aggregate_payload_and_recv_unboxes_it() {
    let ir = emit_atom_ir(
        "chan_aggregate_ir",
        r#"
struct Point { x: i64, y: i64 }

trusted atom relay(ch: chan<Point>, p: Point) -> Point
requires: true;
ensures: true;
body: {
    send(ch, p);
    recv(ch)
};
"#,
        "relay",
    );
    assert!(
        ir.contains("call ptr @malloc") && ir.contains("payload_box_addr = ptrtoint ptr"),
        "`send` must copy a by-value struct into a heap box and send its address\n{ir}"
    );
    assert!(
        ir.contains("payload_unbox_ptr = inttoptr i64")
            && ir.contains("load { i64, i64 }, ptr %payload_unbox_ptr")
            && ir.contains("call void @free(ptr %payload_unbox_ptr)"),
        "`recv` must load the struct back from the box and free it exactly once\n{ir}"
    );
    assert!(
        ir.contains("define { i64, i64 } @relay"),
        "`recv` on a `chan<Point>` must be typed as the declared struct\n{ir}"
    );
}

#[test]
fn boxed_payload_allocation_failure_aborts_through_the_runtime_instead_of_storing_to_null() {
    let ir = emit_atom_ir(
        "chan_aggregate_alloc_failed_ir",
        r#"
struct Point { x: i64, y: i64 }

trusted atom relay(ch: chan<Point>, p: Point) -> Point
requires: true;
ensures: true;
body: {
    send(ch, p);
    recv(ch)
};
"#,
        "relay",
    );
    assert!(
        ir.contains("payload_box_is_null = icmp eq ptr %payload_box, null")
            && ir.contains("br i1 %payload_box_is_null, label %payload_box_alloc_failed")
            && ir.contains("call void @__mumei_payload_box_alloc_failed(i64 ")
            && ir.contains("unreachable")
            && ir.contains("declare void @__mumei_payload_box_alloc_failed(i64) #0")
            && ir.contains("attributes #0 = { noreturn }"),
        "a null `malloc` result must branch to the runtime's fatal helper before the aggregate is stored\n{ir}"
    );
    let store_idx = ir
        .find("store { i64, i64 } %")
        .expect("boxed send must store the aggregate");
    let branch_idx = ir
        .find("br i1 %payload_box_is_null")
        .expect("boxed send must guard the allocation");
    assert!(
        branch_idx < store_idx,
        "the null guard must dominate the store into the box\n{ir}"
    );
}

#[test]
fn chan_struct_payload_round_trips_by_value_through_send_and_recv() {
    assert_fixture_exits_with_7(
        "chan_struct_round_trip",
        r#"
struct Point { x: i64, y: i64 }

trusted atom relay(ch: chan<Point>, p: Point) -> i64
requires: true;
ensures: true;
body: {
    send(ch, p);
    let q = recv(ch);
    q.y
};

trusted atom main()
requires: true;
ensures: true;
body: {
    relay(0, Point { x: 3, y: 7 })
};
"#,
        "a struct sent by value must arrive with every field intact",
    );
}

#[test]
fn task_join_restores_an_f64_body_result() {
    assert_fixture_exits_with_7(
        "task_join_f64",
        r#"
trusted atom half_more() -> f64
requires: true;
ensures: true;
body: {
    task { 2.5 }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let r = half_more();
    if r == 2.5 { 7 } else { 0 }
};
"#,
        "joining a task whose body yields f64 must restore the double, not an i64 zero",
    );
}

#[test]
fn task_join_restores_a_struct_body_result() {
    assert_fixture_exits_with_7(
        "task_join_struct",
        r#"
struct Point { x: i64, y: i64 }

trusted atom make() -> Point
requires: true;
ensures: true;
body: {
    task { Point { x: 3, y: 7 } }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = make();
    p.y
};
"#,
        "joining a task whose body yields a struct must restore the whole aggregate",
    );
}

#[test]
fn task_group_all_join_restores_the_last_child_f64_result() {
    assert_fixture_exits_with_7(
        "task_group_all_join_f64",
        r#"
trusted atom last() -> f64
requires: true;
ensures: true;
body: {
    task_group {
        task { 1.5 };
        task { 2.5 }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    if last() == 2.5 { 7 } else { 0 }
};
"#,
        "task_group:all must hand back the last child's f64 result bit-for-bit",
    );
}

#[test]
fn task_group_any_join_restores_a_struct_winner_result() {
    assert_fixture_exits_with_7(
        "task_group_any_join_struct",
        r#"
struct Point { x: i64, y: i64 }

trusted atom make() -> Point
requires: true;
ensures: true;
body: {
    task_group:any {
        task { Point { x: 1, y: 7 } };
        task { Point { x: 2, y: 7 } }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = make();
    p.y
};
"#,
        "task_group:any must unbox the winner's struct result exactly once (losers release their own)",
    );
}

#[test]
fn task_group_any_cancelled_struct_recv_yields_a_zeroed_value_instead_of_dereferencing_null() {
    assert_fixture_exits_with_7(
        "task_group_any_cancelled_struct_recv",
        r#"
extern "C" {
    fn usleep(usec: i64) -> i64
        requires: true;
        ensures: true;
}

struct Point { x: i64, y: i64 }

trusted atom wait_point(ch: chan<Point>) -> Point
requires: true;
ensures: true;
body: { recv(ch) };

trusted atom make() -> Point
requires: true;
ensures: true;
body: {
    task_group:any {
        task { usleep(100000); Point { x: 3, y: 7 } };
        task { wait_point(0) }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = make();
    if p.x == 3 { p.y } else { 0 }
};
"#,
        "a `recv` on a `chan<Struct>` woken by task-group cancellation returns no box (slot 0) and must not load from address 0",
    );
}

#[test]
fn task_group_any_cancelled_struct_send_frees_its_dropped_box() {
    let ir = emit_atom_ir(
        "chan_struct_send_owned_ir",
        r#"
struct Point { x: i64, y: i64 }

trusted atom push(ch: chan<Point>, p: Point) -> i64
requires: true;
ensures: true;
body: {
    send(ch, p);
    0
};
"#,
        "push",
    );
    assert!(
        ir.contains("call i64 @__mumei_chan_send_owned")
            && ir.contains("call void @free(ptr %payload_release_ptr)"),
        "a boxed `send` must use the ownership-reporting runtime send and free the box when the runtime dropped it\n{ir}"
    );

    assert_fixture_exits_with_7(
        "task_group_any_cancelled_struct_send",
        r#"
extern "C" {
    fn usleep(usec: i64) -> i64
        requires: true;
        ensures: true;
}

struct Point { x: i64, y: i64 }

trusted atom push_twice(ch: chan<Point>) -> Point
requires: true;
ensures: true;
body: {
    send(ch, Point { x: 1, y: 2 });
    send(ch, Point { x: 3, y: 4 });
    Point { x: 9, y: 9 }
};

trusted atom make() -> Point
requires: true;
ensures: true;
body: {
    task_group:any {
        task { usleep(100000); Point { x: 3, y: 7 } };
        task { push_twice(0) }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = make();
    if p.x == 3 { p.y } else { 0 }
};
"#,
        "a boxed `send` blocked on a full channel and then cancelled must free its box and let the winner's result through",
    );
}

#[test]
fn chan_send_rejects_an_array_payload() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let fixture = write_fixture(
        "chan_array_payload_rejected",
        r#"
trusted atom relay(ch: chan<[i64]>, a: [i64]) -> i64
requires: true;
ensures: true;
body: {
    send(ch, a);
    0
};

trusted atom main()
requires: true;
ensures: true;
body: { 0 };
"#,
    );
    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .output()
        .expect("run chan<[i64]> fixture");
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success() && combined.contains("channel send of an array payload is not supported"),
        "an array fat pointer has no by-value channel encoding and must be rejected at codegen\n{combined}"
    );
}

#[test]
fn chan_send_accepts_a_struct_whose_layout_matches_the_array_fat_pointer() {
    assert_fixture_exits_with_7(
        "chan_label_struct_payload",
        r#"
extern "C" {
    fn strcmp(a: Str, b: Str) -> i64
        requires: true; ensures: true;
}
struct Label { id: i64, text: Str }

trusted atom relay(ch: chan<Label>, p: Label) -> Label
requires: true;
ensures: true;
body: { send(ch, p); recv(ch) };

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = relay(0, Label { id: 17, text: "struct-text" });
    if p.id == 17 { if strcmp(p.text, "struct-text") == 0 { 7 } else { 0 } } else { 0 }
};
"#,
        "a `{ i64, Str }` struct shares the array fat-pointer LLVM layout but is a by-value struct payload; the array guard must key on the declared type name",
    );
}

fn assert_fixture_is_rejected(name: &str, source: &str, diagnostic: &str, what: &str) {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let fixture = write_fixture(name, source);
    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .output()
        .unwrap_or_else(|err| panic!("failed to run {what} fixture: {err}"));
    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove concurrency fixture dir");
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success() && combined.contains(diagnostic),
        "{what}\n{combined}"
    );
}

#[test]
fn chan_send_rejects_an_aggregate_through_a_scalar_channel() {
    assert_fixture_is_rejected(
        "chan_struct_into_scalar_rejected",
        r#"
struct Point { x: i64, y: i64 }

trusted atom relay(ch: chan<i64>, p: Point) -> i64
requires: true;
ensures: true;
body: { send(ch, p); recv(ch) };

trusted atom main()
requires: true;
ensures: true;
body: { relay(0, Point { x: 1, y: 2 }) };
"#,
        "does not match the declared payload type",
        "a struct sent through `chan<i64>` would be boxed and its address read back as data without ever being freed; codegen must reject the mismatch",
    );
}

#[test]
fn task_group_any_rejects_mixed_result_types_when_a_child_returns_an_aggregate() {
    assert_fixture_is_rejected(
        "task_group_any_mixed_struct_rejected",
        r#"
struct Point { x: i64, y: i64 }

trusted atom pick() -> i64
requires: true;
ensures: true;
body: {
    task_group:any {
        task { Point { x: 3, y: 7 } };
        task { 42 }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: { pick() };
"#,
        "task_group:any children must share one result type",
        "a `task_group:any` mixing a struct child with an i64 child cannot restore or free an aggregate winner and must be rejected",
    );
}

#[test]
fn chan_send_rejects_a_same_layout_struct_of_another_nominal_type() {
    assert_fixture_is_rejected(
        "chan_same_layout_struct_rejected",
        r#"
struct Point { x: i64, y: i64 }
struct Pair { a: i64, b: i64 }

trusted atom relay(ch: chan<Point>, q: Pair) -> Point
requires: true;
ensures: true;
body: { send(ch, q); recv(ch) };

trusted atom main()
requires: true;
ensures: true;
body: { let p = relay(0, Pair { a: 1, b: 2 }); p.x };
"#,
        "send on 'chan<Point>' expects struct 'Point' but got struct 'Pair'",
        "`Point` and `Pair` share one LLVM layout, so only the nominal type checker can tell a `Pair` sent on `chan<Point>` apart",
    );
}

#[test]
fn task_group_any_rejects_same_layout_structs_of_different_nominal_types() {
    assert_fixture_is_rejected(
        "task_group_any_same_layout_struct_rejected",
        r#"
struct Point { x: i64, y: i64 }
struct Pair { a: i64, b: i64 }

trusted atom pick() -> Point
requires: true;
ensures: true;
body: {
    task_group:any {
        task { Point { x: 3, y: 7 } };
        task { Pair { a: 1, b: 2 } }
    }
};

trusted atom main()
requires: true;
ensures: true;
body: { let p = pick(); p.x };
"#,
        "task_group:any children yield struct 'Point' and struct 'Pair'",
        "a `task_group:any` mixing two same-layout structs must be rejected nominally even though codegen sees one LLVM type",
    );
}
