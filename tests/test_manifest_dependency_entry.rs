use std::fs;
use std::path::Path;
use std::process::Command;

#[cfg(unix)]
use std::{os::unix::fs::PermissionsExt, process::Output};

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

#[cfg(unix)]
const GIT_SENTINEL: &str = "FAKE_GIT_CREDENTIAL_SENTINEL";

#[cfg(unix)]
const FAKE_GIT: &str = r#"#!/bin/sh
printf '%s\n' "$EXPECTED_GIT_URL" "$GIT_TEST_SENTINEL"
printf '%s\n' "$EXPECTED_GIT_URL" "$GIT_TEST_SENTINEL" >&2
case "$1" in
  clone)
    found=
    for arg; do
      if [ "$arg" = "$EXPECTED_GIT_URL" ]; then found=yes; fi
    done
    [ "$found" = yes ] || exit 23
    if [ "$GIT_TEST_CLONE_SUCCEEDS" != yes ]; then exit 128; fi
    /bin/mkdir "$arg"
    ;;
  checkout)
    [ "$2" = fake-revision ] || exit 24
    : > checkout-ran
    exit 1
    ;;
  *) exit 25 ;;
esac
"#;

#[cfg(unix)]
fn git_dependency_command(root: &Path, url: &str, clone_succeeds: bool) -> Command {
    let git = root.join("git");
    fs::write(&git, FAKE_GIT).unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    command
        .current_dir(root)
        .env("HOME", root)
        .env("PATH", root)
        .env("EXPECTED_GIT_URL", url)
        .env("GIT_TEST_SENTINEL", GIT_SENTINEL)
        .env(
            "GIT_TEST_CLONE_SUCCEEDS",
            if clone_succeeds { "yes" } else { "no" },
        )
        .env_remove("MUMEI_PROOF_BUNDLE");
    command
}

#[cfg(unix)]
fn git_diagnostics(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stdout.contains(GIT_SENTINEL),
        "Git credential leaked to stdout"
    );
    assert!(
        !stderr.contains(GIT_SENTINEL),
        "Git credential leaked to stderr"
    );
    format!("{stdout}\n{stderr}")
}

#[cfg(unix)]
#[test]
fn git_clone_failures_only_report_safe_diagnostics() {
    for (url, safe_url) in [
        (
            format!("https://user:{GIT_SENTINEL}@example.invalid/repo.git"),
            "https://example.invalid/repo.git",
        ),
        (
            format!("https://user:pass/{GIT_SENTINEL}@example.invalid/repo.git"),
            "https://example.invalid/repo.git",
        ),
        (
            "https://example.invalid/@org/repo.git".to_owned(),
            "https://example.invalid/@org/repo.git",
        ),
        (
            "https://example.invalid:8443/@org/repo.git".to_owned(),
            "https://example.invalid:8443/@org/repo.git",
        ),
        (
            "https://[::1]:8443/@org/repo.git".to_owned(),
            "https://[::1]:8443/@org/repo.git",
        ),
        (
            format!("ssh://{GIT_SENTINEL}@example.invalid/repo.git"),
            "ssh://example.invalid/repo.git",
        ),
        (
            format!("https://example.invalid/repo.git?token={GIT_SENTINEL}"),
            "https://example.invalid/repo.git",
        ),
        (
            format!("https://example.invalid/repo.git#{GIT_SENTINEL}"),
            "https://example.invalid/repo.git",
        ),
        (format!("{GIT_SENTINEL}@example.invalid:repo.git"), ""),
        (String::new(), ""),
    ] {
        let workspace = tempfile::tempdir().unwrap();
        let root = workspace.path();
        project(root, &format!(r#"{{ git = "{url}" }}"#));
        let output = git_dependency_command(root, &url, false)
            .args(["verify", "--strict-imports", "--json", "main.mm"])
            .output()
            .unwrap();
        let diagnostics = git_diagnostics(&output);
        assert_ne!(output.status.code(), Some(0), "{diagnostics}");
        let message = if safe_url.is_empty() {
            "git clone failed for dependency 'fixture':".to_owned()
        } else {
            format!("git clone failed for dependency 'fixture' ({safe_url}):")
        };
        assert!(diagnostics.contains(&message), "{diagnostics}");
        assert!(diagnostics.contains("exit status: 128"), "{diagnostics}");
    }
}

#[cfg(unix)]
#[test]
fn git_checkout_does_not_pipe_through_remote_credentials() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    let url = format!("https://user:{GIT_SENTINEL}@example.invalid/repo.git");
    project(
        root,
        &format!(r#"{{ git = "{url}", rev = "fake-revision" }}"#),
    );
    let output = git_dependency_command(root, &url, true)
        .args(["verify", "--json", "main.mm"])
        .output()
        .unwrap();
    let diagnostics = git_diagnostics(&output);
    assert!(output.status.success(), "{diagnostics}");
    assert!(
        diagnostics.contains("Dependency 'fixture': cloned"),
        "{diagnostics}"
    );
    assert!(
        diagnostics.contains("no entry file found in cloned repo"),
        "{diagnostics}"
    );
    assert!(root.join(".mumei/packages/fixture/checkout-ran").is_file());
}

#[cfg(unix)]
#[test]
fn git_add_keeps_the_original_url_in_the_manifest_but_not_in_diagnostics() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    let url = format!("https://user:{GIT_SENTINEL}@example.invalid/repo.git?token=other/{GIT_SENTINEL}#{GIT_SENTINEL}");
    let output = git_dependency_command(root, &url, false)
        .args(["add", &url])
        .output()
        .unwrap();
    let diagnostics = git_diagnostics(&output);
    assert!(output.status.success(), "{diagnostics}");
    assert!(
        diagnostics.contains("Cloning https://example.invalid/repo.git..."),
        "{diagnostics}"
    );
    assert!(diagnostics.contains("git clone failed"), "{diagnostics}");
    let manifest = fs::read_to_string(root.join("mumei.toml")).unwrap();
    assert!(manifest.contains(&format!(r#"repo = {{ git = "{url}" }}"#)));
}

#[cfg(unix)]
#[test]
fn git_add_strips_scp_style_userinfo_from_the_dependency_name() {
    let workspace = tempfile::tempdir().unwrap();
    let root = workspace.path();
    project(root, r#"{ path = "dep" }"#);
    let url = format!("user:{GIT_SENTINEL}@example.invalid:repo.git");
    let output = git_dependency_command(root, &url, false)
        .args(["add", &url])
        .output()
        .unwrap();
    let diagnostics = git_diagnostics(&output);
    assert!(output.status.success(), "{diagnostics}");
    assert!(
        diagnostics.contains("Adding git dependency: repo\n"),
        "{diagnostics}"
    );
    let manifest = fs::read_to_string(root.join("mumei.toml")).unwrap();
    assert!(manifest.contains(&format!(r#"repo = {{ git = "{url}" }}"#)));
}
