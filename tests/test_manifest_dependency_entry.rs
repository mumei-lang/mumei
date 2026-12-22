use std::fs;
use std::path::Path;
use std::process::Command;

const ROOT: &str = "atom main() -> i64
  requires: true;
  ensures: result == 0;
  body: 0;
";
const VALID_DEP: &str = "effect ManifestLevel(x: i64) where x >= 0;\n";

fn project(root: &Path, spec: &str) {
    fs::write(
        root.join("mumei.toml"),
        format!(
            "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\
             [dependencies]\nfixture = {spec}\n"
        ),
    )
    .unwrap();
    fs::write(root.join("main.mm"), ROOT).unwrap();
}

fn verify(root: &Path, flags: &[&str], code: i32) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--disable-spurious-detection")
        .arg("--json")
        .args(flags)
        .arg("main.mm")
        .current_dir(root)
        .env("HOME", root)
        .env_remove("MUMEI_PROOF_BUNDLE")
        .output()
        .unwrap();
    let diagnostics = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(code), "{diagnostics}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["exit_code"], code, "{diagnostics}");
    diagnostics
}

#[test]
fn malformed_entry_blocks_verification_for_every_dependency_source() {
    for (spec, directory) in [
        (r#"{ path = "dep" }"#, "dep"),
        (r#"{ git = "unused" }"#, ".mumei/packages/fixture"),
        (r#""0.1.0""#, "dep"),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();
        project(root, spec);
        let dependency = root.join(directory);
        fs::create_dir_all(dependency.join("src")).unwrap();
        if spec == r#""0.1.0""# {
            fs::create_dir(root.join(".mumei")).unwrap();
            let registry = serde_json::json!({
                "packages": {"fixture": {"latest": "0.1.0", "versions": {"0.1.0": {
                    "path": dependency, "published_at": "", "atom_count": 0, "verified": false
                }}}}
            });
            fs::write(root.join(".mumei/registry.json"), registry.to_string()).unwrap();
        }
        fs::write(dependency.join("main.mm"), VALID_DEP).unwrap();
        fs::write(
            dependency.join("src/main.mm"),
            "import \"not_loaded\";\n@\n",
        )
        .unwrap();

        let text = verify(root, &[], 4);
        assert!(text.contains("Dependency 'fixture' module"), "{text}");
        assert!(
            text.contains("src/main.mm") && text.contains("has syntax errors"),
            "{text}"
        );
        assert!(!text.contains("not_loaded.mm"), "{text}");
    }
}

#[test]
fn duplicate_effect_formal_is_rejected_before_any_use() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    fs::create_dir(root.join("dep")).unwrap();
    fs::write(
        root.join("dep/fixture.mm"),
        "effect ManifestLevel(x: i64, x: i64) where true;\n",
    )
    .unwrap();

    for flags in [
        &[][..],
        &["--strict-imports"],
        &["--allow-lean-verified"],
        &["--bitvec-i64"],
    ] {
        let text = verify(root, flags, 4);
        assert!(text.contains("has syntax errors"), "{text}");
        assert!(
            text.contains("duplicate formal parameter name 'x'"),
            "{text}"
        );
    }
}

#[test]
fn valid_dependency_effect_constraint_is_used() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    fs::create_dir(root.join("dep")).unwrap();
    fs::write(root.join("dep/main.mm"), VALID_DEP).unwrap();
    for (value, code) in [(0, 0), (-1, 1)] {
        fs::write(
            root.join("main.mm"),
            format!(
                "atom main() -> i64
                  effects: [ManifestLevel({value})];
                  requires: true;
                  ensures: result == 0;
                  body: {{ perform ManifestLevel.use({value}); 0 }}"
            ),
        )
        .unwrap();
        let text = verify(root, &[], code);
        if code != 0 {
            assert!(
                text.contains("Effect constraint not satisfied at perform site"),
                "{text}"
            );
        }
    }
}

#[test]
fn unreadable_entry_is_not_missing_or_malformed() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    let entry = root.join("dep/src/main.mm");
    fs::create_dir_all(&entry).unwrap();
    fs::write(root.join("dep/main.mm"), VALID_DEP).unwrap();

    for as_directory in [true, false] {
        if !as_directory {
            fs::remove_dir(&entry).unwrap();
            fs::write(&entry, [0xff]).unwrap();
        }
        let text = verify(root, &[], 4);
        assert!(
            text.contains("Failed to read dependency 'fixture'"),
            "{text}"
        );
        assert!(text.contains("src/main.mm"), "{text}");
        assert!(!text.contains("has syntax errors"), "{text}");
    }
}

#[test]
fn regular_file_src_does_not_block_fallback_entry_candidates() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    fs::create_dir(root.join("dep")).unwrap();
    fs::write(root.join("dep/src"), "not a directory").unwrap();
    fs::write(root.join("dep/main.mm"), VALID_DEP).unwrap();

    verify(root, &[], 0);
}

#[test]
fn resolution_error_does_not_hide_malformed_later_dependency() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    fs::write(
        root.join("mumei.toml"),
        "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\
         [dependencies]\n\
         a_broken = { path = \"broken\" }\n\
         z_malformed = { path = \"malformed\" }\n",
    )
    .unwrap();
    fs::write(root.join("main.mm"), ROOT).unwrap();
    fs::create_dir(root.join("broken")).unwrap();
    fs::write(root.join("broken/main.mm"), "import \"missing\";\n").unwrap();
    fs::create_dir(root.join("malformed")).unwrap();
    fs::write(root.join("malformed/main.mm"), "@\n").unwrap();

    let text = verify(root, &[], 4);
    assert!(text.contains("Dependency 'z_malformed' module"), "{text}");
    assert!(text.contains("has syntax errors"), "{text}");
}

#[test]
fn missing_dependency_entry_keeps_existing_warning() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    fs::create_dir(root.join("dep")).unwrap();

    let text = verify(root, &[], 0);
    assert!(
        text.contains("Dependency 'fixture': no entry file found"),
        "{text}"
    );
}
