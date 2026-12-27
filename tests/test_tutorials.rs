//! Runs every example in `docs/tutorials/` so the prose cannot drift from the verifier.
//!
//! Each fenced block is bound to the HTML comment on the line above it:
//! - `<!-- mumei-verify: FILE exit=N [ARGS] -->` + `mumei`: verified, exit code checked.
//! - `<!-- mumei-output: FILE -->` + `text`: each line appears, in order, in that run's stdout.
//! - `<!-- mumei-json: FILE /pointer -->` + `json`: subset of that run's `--json` payload.
//!
//! `FILE` under `reports/` refers to an artifact written by `--emit repro` instead.

use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

const GITHUB_PREFIX: &str = "https://github.com/mumei-lang/mumei/blob/develop/";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn tutorials() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(repo_root().join("docs/tutorials"))
        .expect("read docs/tutorials")
        .map(|entry| entry.expect("dir entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no tutorials found");
    paths
}

struct Block {
    marker: Option<String>,
    language: String,
    body: String,
}

fn fenced_blocks(markdown: &str) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut marker = None;
    let mut lines = markdown.lines();
    while let Some(line) = lines.next() {
        if let Some(language) = line.strip_prefix("```") {
            let mut body = String::new();
            for inner in lines.by_ref().take_while(|inner| *inner != "```") {
                body.push_str(inner);
                body.push('\n');
            }
            blocks.push(Block {
                marker: marker.take(),
                language: language.to_string(),
                body,
            });
        } else if let Some(comment) = line.strip_prefix("<!-- mumei-") {
            assert!(marker.is_none(), "marker without a block before: {line}");
            marker = Some(
                comment
                    .strip_suffix(" -->")
                    .unwrap_or_else(|| panic!("unterminated marker: {line}"))
                    .to_string(),
            );
        } else {
            assert!(
                marker.is_none(),
                "a marker must sit directly above its block"
            );
        }
    }
    assert!(marker.is_none(), "marker without a block: {marker:?}");
    blocks
}

fn verify(dir: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MUMEI_") {
            command.env_remove(name);
        }
    }
    command
        .current_dir(dir)
        .arg("verify")
        .args(args)
        .output()
        .expect("run mumei verify")
}

struct Run {
    dir: TempDir,
    stdout: String,
}

fn run_example(context: &str, file: &str, source: &str, exit: i32, extra: &[&str]) -> Run {
    let dir = tempfile::tempdir().expect("create tutorial directory");
    fs::write(dir.path().join(file), source).expect("write tutorial source");
    let mut args = vec![file];
    args.extend_from_slice(extra);
    let repro = extra.contains(&"repro");
    if repro {
        args.extend(["--report-dir", "reports"]);
    }
    let output = verify(dir.path(), &args);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(
        output.status.code(),
        Some(exit),
        "{context}: {file}\n{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    if repro {
        let stem = file.strip_suffix(".mm").expect(".mm example");
        let fixture = format!("reports/{stem}.repro.mm");
        let replay = verify(dir.path(), &[&fixture]);
        assert_eq!(
            replay.status.code(),
            Some(1),
            "{context}: replaying {fixture} must reproduce the refutation\n{}",
            String::from_utf8_lossy(&replay.stdout)
        );
    }
    Run { dir, stdout }
}

fn assert_lines_in_order(context: &str, expected: &str, actual: &str) {
    let mut actual_lines = actual.lines();
    for needle in expected.lines().map(str::trim).filter(|l| !l.is_empty()) {
        assert!(
            actual_lines.any(|line| line.contains(needle)),
            "{context}: missing or out of order {needle:?}\n{actual}"
        );
    }
}

fn is_subset(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(expected), Value::Object(actual)) => expected
            .iter()
            .all(|(key, value)| actual.get(key).is_some_and(|other| is_subset(value, other))),
        (Value::Array(expected), Value::Array(actual)) => expected
            .iter()
            .all(|value| actual.iter().any(|other| is_subset(value, other))),
        _ => expected == actual,
    }
}

#[test]
fn tutorial_examples_match_the_verifier() {
    for path in tutorials() {
        let name = path.file_name().expect("file name").to_string_lossy();
        let markdown = fs::read_to_string(&path).expect("read tutorial");
        let mut runs: HashMap<String, (String, Run)> = HashMap::new();
        for block in fenced_blocks(&markdown) {
            let Some(marker) = block.marker else {
                assert_ne!(block.language, "mumei", "{name}: unverified mumei block");
                continue;
            };
            let (kind, rest) = marker.split_once(": ").expect("marker kind");
            let words: Vec<&str> = rest.split_whitespace().collect();
            let file = words[0];
            match kind {
                "verify" => {
                    assert_eq!(block.language, "mumei", "{name}: {marker}");
                    let exit = words[1]
                        .strip_prefix("exit=")
                        .and_then(|code| code.parse().ok())
                        .unwrap_or_else(|| panic!("{name}: bad exit in {marker}"));
                    let run = run_example(&name, file, &block.body, exit, &words[2..]);
                    if let Some((source, _)) = runs.get(file) {
                        assert_eq!(source, &block.body, "{name}: {file} has two versions");
                    }
                    runs.insert(file.to_string(), (block.body, run));
                }
                "output" => {
                    assert_eq!(block.language, "text", "{name}: {marker}");
                    let actual = if file.starts_with("reports/") {
                        read_artifact(&name, &runs, file)
                    } else {
                        runs[file].1.stdout.clone()
                    };
                    assert_lines_in_order(&format!("{name}: {file}"), &block.body, &actual);
                }
                "json" => {
                    assert_eq!(block.language, "json", "{name}: {marker}");
                    let actual = if file.starts_with("reports/") {
                        read_artifact(&name, &runs, file)
                    } else {
                        let (source, _) = &runs[file];
                        let dir = tempfile::tempdir().expect("create json directory");
                        fs::write(dir.path().join(file), source).expect("write tutorial source");
                        let output = verify(dir.path(), &[file, "--json"]);
                        String::from_utf8(output.stdout).expect("utf8 json")
                    };
                    let actual: Value = serde_json::from_str(&actual)
                        .unwrap_or_else(|e| panic!("{name}: {file}: {e}\n{actual}"));
                    let actual = actual
                        .pointer(words.get(1).copied().unwrap_or(""))
                        .unwrap_or_else(|| panic!("{name}: missing pointer in {marker}"));
                    let expected: Value = serde_json::from_str(&block.body)
                        .unwrap_or_else(|e| panic!("{name}: invalid json block: {e}"));
                    assert!(
                        is_subset(&expected, actual),
                        "{name}: {marker} drifted\nactual: {actual:#}"
                    );
                }
                other => panic!("{name}: unknown marker mumei-{other}"),
            }
        }
        assert!(!runs.is_empty(), "{name}: no verified examples");
    }
}

fn read_artifact(context: &str, runs: &HashMap<String, (String, Run)>, file: &str) -> String {
    runs.values()
        .find_map(|(_, run)| fs::read_to_string(run.dir.path().join(file)).ok())
        .unwrap_or_else(|| panic!("{context}: no example wrote {file}"))
}

#[test]
fn tutorial_links_resolve_and_are_indexed() {
    let root = repo_root();
    let hub_path = root.join("docs/README.md");
    let hub = fs::read_to_string(&hub_path).expect("read docs/README.md");
    let mut pages = tutorials();
    for page in &pages {
        let relative = page.strip_prefix(&root).expect("inside repo");
        let link = format!("({GITHUB_PREFIX}{})", relative.display());
        assert!(hub.contains(&link), "docs/README.md must link {link}");
    }
    pages.push(hub_path);

    for page in pages {
        let markdown = fs::read_to_string(&page).expect("read page");
        for rest in markdown.split("](").skip(1) {
            let target = rest.split(')').next().expect("link target");
            let (base, target) = match target.strip_prefix(GITHUB_PREFIX) {
                Some(repo_relative) => (root.as_path(), repo_relative),
                None if target.contains("://") => continue,
                None => (page.parent().expect("parent"), target),
            };
            let (file, anchor) = target.split_once('#').unwrap_or((target, ""));
            let resolved = if file.is_empty() {
                page.clone()
            } else {
                base.join(file)
            };
            assert!(
                resolved.exists(),
                "{}: broken link {target}",
                page.display()
            );
            if !anchor.is_empty() {
                let linked = fs::read_to_string(&resolved).expect("read linked page");
                assert!(
                    linked
                        .lines()
                        .filter(|line| line.starts_with('#'))
                        .any(|line| slug(line) == anchor),
                    "{}: missing anchor {target}",
                    page.display()
                );
            }
        }
    }
}

fn slug(heading: &str) -> String {
    heading
        .trim_start_matches('#')
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-' || *c == '_')
        .collect::<String>()
        .replace(' ', "-")
}
