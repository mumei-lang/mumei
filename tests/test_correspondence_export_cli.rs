use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

const SOURCE: &str = "atom clamp_positive(x: i64) -> i64\nrequires: true;\nensures: result >= 0;\nbody: { if x < 0 { 0 } else { x } };\n";
const EXPECTED_INPUT: &str = "(set-logic QF_BV)\n(declare-fun input_0 () (_ BitVec 64))\n(assert (and true (not (bvsge (ite (bvslt input_0 #x0000000000000000) #x0000000000000000 input_0) #x0000000000000000))))\n(check-sat)\n";
const P2_DIVISION_SOURCE: &str = "atom divide(x: i64, y: i64) -> i64\nrequires: y != 0;\nensures: result == x;\nbody: { x / y };\n";

fn command(input: &Path, output_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .args(["evidence", "export-smt-correspondence"])
        .arg(input)
        .arg("--output-dir")
        .arg(output_dir);
    command
}

fn write_source(dir: &Path) -> std::path::PathBuf {
    write_source_text(dir, SOURCE)
}

fn write_source_text(dir: &Path, source: &str) -> std::path::PathBuf {
    let input = dir.join("input.mm");
    fs::write(&input, source).unwrap();
    input
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[test]
fn exports_fixed_bundle_with_bound_digests() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_source(dir.path());
    let output_dir = dir.path().join("bundle");
    let output = command(&input, &output_dir).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("canonical export only"));
    assert!(!stdout.contains("clamp_positive"));
    assert!(!stdout.contains(dir.path().to_str().unwrap_or_default()));

    let mut names = fs::read_dir(&output_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(
        names,
        [
            "correspondence-manifest.json",
            "semantic-contract.json",
            "solver-input.smt2",
            "source.mm"
        ]
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for name in &names {
            assert_eq!(
                fs::metadata(output_dir.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600,
                "{name}"
            );
        }
    }
    assert_eq!(
        fs::read_to_string(output_dir.join("source.mm")).unwrap(),
        SOURCE
    );
    assert_eq!(
        fs::read_to_string(output_dir.join("solver-input.smt2")).unwrap(),
        EXPECTED_INPUT
    );
    let manifest_bytes = fs::read(output_dir.join("correspondence-manifest.json")).unwrap();
    let contract_bytes = fs::read(output_dir.join("semantic-contract.json")).unwrap();
    let input_bytes = fs::read(output_dir.join("solver-input.smt2")).unwrap();
    let manifest: Value = serde_json::from_slice(&manifest_bytes).unwrap();
    assert_eq!(
        manifest["schema_version"],
        "mumei.semantic-correspondence-manifest/v1"
    );
    assert_eq!(manifest["source"]["sha256"], digest(SOURCE.as_bytes()));
    assert_eq!(
        manifest["semantic_contract"]["sha256"],
        digest(&contract_bytes)
    );
    assert_eq!(manifest["solver_input"]["sha256"], digest(&input_bytes));
    let contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
    assert_eq!(
        contract["schema_version"],
        "mumei.external-correspondence-contract/v1"
    );
    assert_eq!(
        contract["transformation"]["output_identity"],
        digest(&input_bytes)
    );
    assert_eq!(
        contract["transformation"]["validation"],
        "not_executed_by_exporter"
    );
}

#[test]
fn exported_fixture_bundle_matches_the_checked_in_golden() {
    let fixture_dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/correspondence-export");
    let input = fixture_dir.join("source.mm");
    let dir = tempfile::tempdir().unwrap();
    let output_dir = dir.path().join("bundle");
    let output = command(&input, &output_dir).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for name in [
        "correspondence-manifest.json",
        "semantic-contract.json",
        "solver-input.smt2",
        "source.mm",
    ] {
        assert_eq!(
            fs::read(output_dir.join(name)).unwrap(),
            fs::read(fixture_dir.join(name)).unwrap(),
            "{name}"
        );
    }
}

#[test]
fn exports_p2_division_profile_and_guarded_solver_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_source_text(dir.path(), P2_DIVISION_SOURCE);
    let output_dir = dir.path().join("bundle");
    let output = command(&input, &output_dir).output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest: Value =
        serde_json::from_slice(&fs::read(output_dir.join("correspondence-manifest.json")).unwrap())
            .unwrap();
    let contract: Value =
        serde_json::from_slice(&fs::read(output_dir.join("semantic-contract.json")).unwrap())
            .unwrap();
    assert_eq!(
        manifest["source_profile"],
        "mumei.pure-i64-arithmetic-bitvector/v1"
    );
    assert_eq!(
        contract["profile"],
        "mumei.pure-i64-arithmetic-bitvector/v1"
    );
    assert_eq!(
        contract["specification_sha256"],
        "f25d58c0d56572ca207670e067f3d63f78e2b3a14f8d9057dbfd1fb2f7a13566"
    );
    let solver_input = fs::read_to_string(output_dir.join("solver-input.smt2")).unwrap();
    assert!(solver_input.contains(
        "(not (and (and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff)))) (= (bvsdiv input_0 input_1) input_0)))"
    ));

    let guarded_source = "atom guarded_divide(x: i64, y: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { if x > 0 { x / y } else { 0 } };\n";
    let guarded_input = write_source_text(dir.path(), guarded_source);
    let guarded_dir = dir.path().join("guarded-bundle");
    let guarded_output = command(&guarded_input, &guarded_dir).output().unwrap();
    assert!(
        guarded_output.status.success(),
        "{}",
        String::from_utf8_lossy(&guarded_output.stderr)
    );
    let guarded_solver_input = fs::read_to_string(guarded_dir.join("solver-input.smt2")).unwrap();
    assert!(guarded_solver_input.contains(
        "(=> (bvsgt input_0 #x0000000000000000) (and (not (= input_1 #x0000000000000000)) (not (and (= input_0 #x8000000000000000) (= input_1 #xffffffffffffffff)))))"
    ));
}

#[test]
fn repeated_exports_are_byte_identical_and_existing_members_are_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_source(dir.path());
    let first_dir = dir.path().join("first");
    let second_dir = dir.path().join("second");
    assert!(command(&input, &first_dir)
        .output()
        .unwrap()
        .status
        .success());
    assert!(command(&input, &second_dir)
        .output()
        .unwrap()
        .status
        .success());
    for name in [
        "correspondence-manifest.json",
        "semantic-contract.json",
        "solver-input.smt2",
        "source.mm",
    ] {
        assert_eq!(
            fs::read(first_dir.join(name)).unwrap(),
            fs::read(second_dir.join(name)).unwrap(),
            "{name}"
        );
    }

    let before = fs::read(first_dir.join("source.mm")).unwrap();
    let output = command(&input, &first_dir).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read(first_dir.join("source.mm")).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn symlinked_input_is_rejected_without_writing_members() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_source(dir.path());
    let input_link = dir.path().join("input-link.mm");
    std::os::unix::fs::symlink(&input, &input_link).unwrap();
    let output_dir = dir.path().join("bundle");
    let output = command(&input_link, &output_dir).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!output_dir.exists());
}

#[cfg(unix)]
#[test]
fn symlinked_output_directory_is_rejected_without_writing_members() {
    let dir = tempfile::tempdir().unwrap();
    let input = write_source(dir.path());
    let target = dir.path().join("target");
    fs::create_dir(&target).unwrap();
    let output_dir = dir.path().join("bundle-link");
    std::os::unix::fs::symlink(&target, &output_dir).unwrap();
    let output = command(&input, &output_dir).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
}

#[test]
fn unsupported_source_fails_closed_without_bundle() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("bad.mm");
    fs::write(
        &input,
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x + 1;\nbody: { x + 1 };\n",
    )
    .unwrap();
    let output_dir = dir.path().join("bundle");
    let output = command(&input, &output_dir).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(!output_dir.exists());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("x + 1"));
}

#[test]
fn unmatched_delimiter_sources_terminate_and_fail_closed() {
    let cases = [
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: (;\n",
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: );\n",
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: if x < 0 { 0\n",
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x;\nbody: { ( } );\n",
        "atom f(x: i64) -> i64\nrequires: true;\nensures: result == x);\nbody: { x };\n",
    ];
    for (idx, source) in cases.iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join(format!("unmatched_{idx}.mm"));
        fs::write(&input, source).unwrap();
        let output_dir = dir.path().join("bundle");
        let output = command(&input, &output_dir).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "case {idx}: {source}");
        assert!(output.stdout.is_empty(), "case {idx}");
        assert!(!output_dir.exists(), "case {idx}");
    }
}
