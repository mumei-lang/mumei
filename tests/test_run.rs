use std::path::Path;
use std::process::Command;

fn write_fixture(name: &str, source: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("mumei_run_test_{}_{}", name, std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale run fixture dir");
    }
    std::fs::create_dir_all(&dir).expect("create run fixture dir");
    let path = dir.join("main.mm");
    std::fs::write(&path, source).expect("write run fixture");
    path
}

fn rust_ffi_command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    // Cargo 1.91+ shares intermediates here; each fixture still links its own static library.
    command.env(
        "CARGO_BUILD_BUILD_DIR",
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("mumei-run-ffi-build"),
    );
    command
}

#[test]
fn run_command_verifies_links_and_executes_atom_main() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "basic",
        r#"
atom helper()
requires: true;
ensures: result == 0;
body: { 0 };

atom main()
requires: true;
ensures: result == 0;
body: { helper() };
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run: {err}"));

    assert!(
        output.status.success(),
        "mumei run should return atom main exit code\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Mumei Run: verify"));
    assert!(stdout.contains("Linking"));

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_can_emit_persistent_binary() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "binary",
        r#"
atom main()
requires: true;
ensures: result == 0;
body: { 0 };
"#,
    );
    let out_path = fixture.parent().unwrap().join("app");

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .arg("--emit")
        .arg("binary")
        .arg("-o")
        .arg(&out_path)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run --emit binary: {err}"));

    assert!(
        output.status.success(),
        "mumei run --emit binary should succeed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(Path::new(&out_path).exists(), "binary output should exist");

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_links_rust_ffi_runtime() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "rust_ffi",
        r#"
extern "Rust" {
    fn json_from_bool(value: i64) -> i64
        requires: value >= 0 && value <= 1;
        ensures: result >= 0;
}

atom main()
requires: true;
ensures: result >= 0;
body: { json_from_bool(0) };
"#,
    );

    let output = rust_ffi_command()
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with Rust FFI: {err}"));

    assert_eq!(
        output.status.code(),
        Some(1),
        "json_from_bool should execute via the linked Rust FFI runtime and return handle 1\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_links_imported_std_rust_ffi_runtime() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "std_rust_ffi",
        r#"
import "std/json" as json;

atom main()
requires: true;
ensures: result >= 0;
body: { json.from_bool(1) + json::from_bool(1) };
"#,
    );

    let output = rust_ffi_command()
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with imported Rust FFI: {err}"));

    assert_eq!(
        output.status.code(),
        Some(3),
        "imported std/json FFI should link through both dot and :: qualified calls\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn build_binary_links_imported_std_rust_ffi_runtime() {
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "build_std_rust_ffi",
        r#"
import "std/json" as json;

atom main()
requires: true;
ensures: result >= 0;
body: { json::from_bool(1) };
"#,
    );
    let out_path = fixture.parent().unwrap().join("std_json_app");

    let output = rust_ffi_command()
        .arg("build")
        .arg(&fixture)
        .arg("--emit")
        .arg("binary")
        .arg("-o")
        .arg(&out_path)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to build mumei binary with imported Rust FFI: {err}"));

    assert!(
        output.status.success(),
        "mumei build --emit binary should link imported std/json FFI\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(out_path.exists(), "binary output should exist");

    let binary_output = Command::new(&out_path)
        .output()
        .unwrap_or_else(|err| panic!("failed to run built imported Rust FFI binary: {err}"));

    assert_eq!(
        binary_output.status.code(),
        Some(1),
        "persisted binary should execute imported std/json Rust FFI\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&binary_output.stdout),
        String::from_utf8_lossy(&binary_output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_reads_a_struct_parameter_field() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "struct_field",
        r#"
struct Point { x: i64, y: i64 }

trusted atom get_x(p: Point) -> i64
requires: true;
ensures: true;
body: { p.x };

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = Point { x: 7, y: 1 };
    get_x(p)
};
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with a struct parameter: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "a struct parameter should keep its fields addressable\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_links_a_string_literal_into_a_pie() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "string_literal_pie",
        r#"
trusted atom relay(ch: chan<Str>, s: Str) -> Str
requires: true;
ensures: true;
body: {
    send(ch, s);
    recv(ch)
};

trusted atom main()
requires: true;
ensures: true;
body: {
    let got = relay(0, "hello");
    7
};
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with a string literal: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "a string literal must not emit an absolute relocation that a PIE link rejects\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_returns_a_struct_value_across_atoms() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "struct_return",
        r#"
struct Point { x: i64, y: i64 }

trusted atom make_point() -> Point
requires: true;
ensures: true;
body: { Point { x: 7, y: 1 } };

trusted atom main()
requires: true;
ensures: true;
body: {
    let p = make_point();
    p.x
};
"#,
    );

    let output = Command::new(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with a struct return: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "an atom declared `-> Point` must return the struct itself, not an i64\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_round_trips_a_struct_payload_through_a_channel() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "chan_struct_payload",
        r#"
struct Point { x: i64, y: i64 }

trusted atom relay(ch: chan<Point>, p: Point) -> i64
requires: true;
ensures: true;
body: {
    send(ch, p);
    let q = recv(ch);
    q.x + q.y
};

trusted atom main()
requires: true;
ensures: true;
body: {
    relay(0, Point { x: 3, y: 4 })
};
"#,
    );

    let output = Command::new("timeout")
        .arg("20s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| {
            panic!("failed to run mumei run with a struct channel payload: {err}")
        });

    assert_eq!(
        output.status.code(),
        Some(7),
        "a struct sent by value through `chan<Point>` must arrive with every field intact\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}

#[test]
fn run_command_joins_non_i64_task_results() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let fixture = write_fixture(
        "task_join_non_i64",
        r#"
struct Point { x: i64, y: i64 }

trusted atom half_more() -> f64
requires: true;
ensures: true;
body: { task { 2.5 } };

trusted atom make_point() -> Point
requires: true;
ensures: true;
body: { task { Point { x: 3, y: 4 } } };

trusted atom main()
requires: true;
ensures: true;
body: {
    let r = half_more();
    let p = make_point();
    if r == 2.5 { p.x + p.y } else { 0 }
};
"#,
    );

    let output = Command::new("timeout")
        .arg("20s")
        .arg(bin)
        .arg("run")
        .arg(&fixture)
        .current_dir(manifest_dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei run with non-i64 task joins: {err}"));

    assert_eq!(
        output.status.code(),
        Some(7),
        "joining `task {{ f64 }}` and `task {{ Point }}` must restore both results instead of an i64 zero\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::remove_dir_all(fixture.parent().unwrap()).expect("remove run fixture dir");
}
