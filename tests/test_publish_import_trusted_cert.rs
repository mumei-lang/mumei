use mumei_core::proof_cert::{status, ProofCertificate};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn fresh_dir() -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock is after epoch")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "mumei_publish_trusted_{}_{}_{}",
        std::process::id(),
        nonce,
        DIR_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).expect("create test directory");
    dir
}

fn run_in(dir: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .args(args)
        .current_dir(dir)
        .env("HOME", home)
        .output()
        .expect("run mumei")
}

fn assert_publish_checks_import(implicit_prelude: bool) {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("package");
    let home = dir.path().join("home");
    std::fs::create_dir_all(package.join("std")).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        package.join("mumei.toml"),
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    let (dependency_path, import, caller) = if implicit_prelude {
        (
            "std/prelude.mm",
            "",
            "struct Wrapper { value: i64 }\nimpl Wrapper {\natom caller(x: i64) -> i64\nensures: result == x + 1;\nbody: dep(x);\n}\n",
        )
    } else {
        (
            "dep.mm",
            "import \"dep\";\n",
            "atom caller(x: i64) -> i64\nensures: result == x + 1;\nbody: dep(x);\n",
        )
    };
    let dependency = package.join(dependency_path);
    const CONTRACT: &str = "atom dep(x: i64) -> i64\nensures: result == x + 1;\n";
    std::fs::write(&dependency, format!("{CONTRACT}body: x;\n")).unwrap();
    std::fs::write(package.join("main.mm"), format!("{import}{caller}")).unwrap();

    let publish = run_in(&package, &home, &["publish"]);
    let stderr = String::from_utf8_lossy(&publish.stderr);
    assert_eq!(
        publish.status.code(),
        Some(1),
        "stdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&publish.stdout),
    );
    assert!(
        stderr.contains("unproven import contract(s): dep"),
        "{stderr}"
    );
    assert!(!home.join(".mumei/packages/consumer/0.1.0").exists());
    assert!(!home.join(".mumei/registry.json").exists());

    if !implicit_prelude {
        std::fs::write(
            package.join("main.mm"),
            format!("{import}{}", caller.replace("dep(x)", "dep(x, x)")),
        )
        .unwrap();
        let publish = run_in(&package, &home, &["publish"]);
        let stderr = String::from_utf8_lossy(&publish.stderr);
        assert_eq!(publish.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains("expected 1 argument(s), got 2"), "{stderr}");
        assert!(!stderr.contains("unproven import"), "{stderr}");

        std::fs::write(
            package.join("main.mm"),
            format!("{import}{}", caller.replace("dep(x)", "x + 1")),
        )
        .unwrap();
        let publish = run_in(&package, &home, &["publish"]);
        assert!(publish.status.success(), "{publish:?}");
        std::fs::write(package.join("main.mm"), format!("{import}{caller}")).unwrap();
    }

    std::fs::write(&dependency, format!("{CONTRACT}body: x + 1;\n")).unwrap();
    let cert_path = dependency.parent().unwrap().join(".proof-cert.json");
    let verify = run_in(
        &package,
        &home,
        &[
            "verify",
            "--proof-cert",
            "--output",
            cert_path.to_str().unwrap(),
            dependency_path,
        ],
    );
    assert!(verify.status.success(), "{verify:?}");
    let publish = run_in(&package, &home, &["publish"]);
    assert!(publish.status.success(), "{publish:?}");
    assert!(home
        .join(".mumei/packages/consumer/0.1.0/proof_certificate.json")
        .exists());
}

#[test]
fn publish_refuses_uncertified_import_contract() {
    assert_publish_checks_import(false);
}

#[test]
fn publish_refuses_uncertified_import_in_a_struct_invariant() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("package");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::create_dir(&home).unwrap();
    std::fs::write(
        package.join("mumei.toml"),
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("dep.mm"),
        "atom dep(x: i64) -> i64\nensures: result == x + 1;\nbody: x;\n",
    )
    .unwrap();
    std::fs::write(
        package.join("main.mm"),
        r#"import "dep";
struct Box { x: i64, invariant: dep(self.x) > self.x }
atom use_box(b: Box) -> i64
ensures: result == result;
body: b.x;
"#,
    )
    .unwrap();

    let publish = run_in(&package, &home, &["publish"]);
    let stderr = String::from_utf8_lossy(&publish.stderr);
    assert_eq!(
        publish.status.code(),
        Some(1),
        "stdout:\n{}\nstderr:\n{stderr}",
        String::from_utf8_lossy(&publish.stdout),
    );
    assert!(
        stderr.contains("unproven import contract(s): dep"),
        "{stderr}"
    );
    assert!(!home.join(".mumei/packages/consumer/0.1.0").exists());
    assert!(!home.join(".mumei/registry.json").exists());
}

#[test]
fn publish_refuses_uncertified_implicit_prelude_contract_in_method() {
    assert_publish_checks_import(true);
}

#[test]
fn published_trusted_package_is_accepted_as_a_strict_dependency() {
    let dir = fresh_dir();
    let home = dir.join("home");
    let package = dir.join("trusted_package");
    std::fs::create_dir_all(package.join("src")).expect("create package source directory");
    std::fs::create_dir_all(&home).expect("create isolated home");
    std::fs::write(
        package.join("mumei.toml"),
        "[package]\nname = \"trusted_package\"\nversion = \"0.1.0\"\n",
    )
    .expect("write package manifest");
    std::fs::write(
        package.join("src/main.mm"),
        "trusted atom trusted_value() -> i64\n  requires: true;\n  ensures: result == 7;\n  body: 7;\n",
    )
    .expect("write trusted package source");

    let publish = run_in(&package, &home, &["publish"]);
    assert!(
        publish.status.success(),
        "publish failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&publish.stdout),
        String::from_utf8_lossy(&publish.stderr)
    );

    let published = home.join(".mumei/packages/trusted_package/0.1.0");
    let certificate: ProofCertificate =
        serde_json::from_slice(&std::fs::read(published.join("proof_certificate.json")).unwrap())
            .expect("parse published certificate");
    let trusted = certificate
        .atoms
        .iter()
        .find(|atom| atom.name == "trusted_value")
        .expect("trusted certificate entry");
    assert_eq!(trusted.z3_check_result, status::Z3_SKIPPED);
    assert_eq!(trusted.status, status::TRUSTED);

    let consumer = dir.join("consumer");
    std::fs::create_dir_all(consumer.join("src")).expect("create consumer source directory");
    std::fs::write(
        consumer.join("mumei.toml"),
        format!(
            "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\ntrusted_package = {{ path = \"{}\" }}\n",
            published.display()
        ),
    )
    .expect("write consumer manifest");
    std::fs::write(
        consumer.join("src/main.mm"),
        "atom consumer() -> i64\n  requires: true;\n  ensures: result == 7;\n  body: trusted_package::trusted_value();\n",
    )
    .expect("write consumer source");

    let verify = run_in(
        &consumer,
        &home,
        &["verify", "--strict-imports", "src/main.mm"],
    );
    assert!(
        verify.status.success(),
        "strict dependency verification failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
}
