use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn mumei_command(current_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MUMEI_") {
            command.env_remove(name);
        }
    }
    command.current_dir(current_dir);
    command
}

fn run_verify(rel_path: &str, report_dir: &Path, extra_args: &[&str]) -> Output {
    let root = repo_root();
    let mut args = vec![
        "verify",
        rel_path,
        "--report-dir",
        report_dir.to_str().expect("utf8 report dir"),
    ];
    args.extend_from_slice(extra_args);
    mumei_command(&root)
        .args(args)
        .output()
        .expect("run mumei verify")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

struct ExampleExpectation {
    rel_path: &'static str,
    expected_exit: i32,
    required_stdout: &'static [&'static str],
}

const EXAMPLE_MATRIX: &[ExampleExpectation] = &[
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/withdraw_refuted.mm",
        expected_exit: 1,
        required_stdout: &[
            "failure triage for 'withdraw'",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "outcome: refuted",
            "violated clause: ensures `result >= 0`",
            "amount = 1, balance = 0",
            "counterexample fidelity: exact; validation: validated; provenance: complete",
            "`amount <= balance`",
            "scope: no unqualified success claim",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/withdraw_verified.mm",
        expected_exit: 0,
        required_stdout: &[
            "'withdraw': verified",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "verified within the declared scope",
            "scope: deductively established claims",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/safe_div_refuted.mm",
        expected_exit: 1,
        required_stdout: &[
            "failure triage for 'safe_div'",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "outcome: refuted",
            "dividend = 0, divisor = 0",
            "likely cause: division by zero",
            "`denom != 0`",
            "scope: no unqualified success claim",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/safe_div_verified.mm",
        expected_exit: 0,
        required_stdout: &[
            "'safe_div': verified",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "verified within the declared scope",
            "scope: deductively established claims",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/clamp_refuted.mm",
        expected_exit: 1,
        required_stdout: &[
            "failure triage for 'clamp'",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "outcome: refuted",
            "violated clause: ensures `result <= hi`",
            "hi = -1, lo = 0, x = -1",
            "counterexample fidelity: exact; validation: validated; provenance: complete",
            "`lo <= hi`",
            "scope: no unqualified success claim",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/clamp_verified.mm",
        expected_exit: 0,
        required_stdout: &[
            "'clamp': verified",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "verified within the declared scope",
            "scope: deductively established claims",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/contradictory_spec_refuted.mm",
        expected_exit: 1,
        required_stdout: &[
            "failure triage for 'discount_price'",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "outcome: contradictory spec",
            "no implementation counterexample is claimed",
            "likely cause: contradictory requires/ensures constraints",
            "scope: no unqualified success claim",
            "not established:",
        ],
    },
    ExampleExpectation {
        rel_path: "examples/scalar_beachhead/contradictory_spec_verified.mm",
        expected_exit: 0,
        required_stdout: &[
            "'discount_price': verified",
            "[scope: i64=int/unbounded, f64=exact-rational, effects=none]",
            "verified within the declared scope",
            "scope: deductively established claims",
            "not established:",
        ],
    },
];

#[test]
fn all_scalar_beachhead_mm_files_are_covered_by_matrix_and_browser_page() {
    let root = repo_root();
    let examples_dir = root.join("examples/scalar_beachhead");
    let mut disk_files: Vec<String> = fs::read_dir(&examples_dir)
        .expect("read examples/scalar_beachhead")
        .filter_map(|entry| {
            let path = entry.expect("dir entry").path();
            if path.extension().and_then(|s| s.to_str()) == Some("mm") {
                let rel = path
                    .strip_prefix(&root)
                    .expect("strip repo root")
                    .to_string_lossy()
                    .replace('\\', "/");
                Some(rel)
            } else {
                None
            }
        })
        .collect();
    disk_files.sort();

    let mut matrix_files: Vec<String> = EXAMPLE_MATRIX
        .iter()
        .map(|case| case.rel_path.to_string())
        .collect();
    matrix_files.sort();
    assert_eq!(
        disk_files, matrix_files,
        "every .mm file in examples/scalar_beachhead/ must be tested in EXAMPLE_MATRIX"
    );

    let html = fs::read_to_string(root.join("docs/scalar-examples/index.html")).expect("read HTML");
    let start_marker = r#"<script id="scalar-examples-data" type="application/json">"#;
    let start = html.find(start_marker).expect("data tag") + start_marker.len();
    let end = html[start..].find("</script>").expect("end tag") + start;
    let examples: Vec<Value> = serde_json::from_str(html[start..end].trim()).expect("parse JSON");
    let mut html_files: Vec<String> = examples
        .iter()
        .flat_map(|ex| {
            ["refuted", "verified"]
                .into_iter()
                .map(|m| ex[m]["file"].as_str().expect("file").to_string())
        })
        .collect();
    html_files.sort();
    assert_eq!(
        disk_files, html_files,
        "every .mm file in examples/scalar_beachhead/ must be listed in docs/scalar-examples/index.html"
    );
}

#[test]
fn scalar_beachhead_examples_verify_with_expected_scoped_outcomes() {
    let dir = tempfile::Builder::new()
        .prefix("u8-scalar-examples-")
        .tempdir()
        .expect("create tempdir");

    for case in EXAMPLE_MATRIX {
        let full_path = repo_root().join(case.rel_path);
        assert!(
            full_path.is_file(),
            "missing scalar example file: {}",
            case.rel_path
        );

        let output = run_verify(case.rel_path, dir.path(), &[]);
        let code = output.status.code().unwrap_or(-1);
        let out = stdout(&output);
        let err = stderr(&output);

        assert_eq!(
            code, case.expected_exit,
            "unexpected exit code for {}:\nSTDOUT:\n{}\nSTDERR:\n{}",
            case.rel_path, out, err
        );

        for needle in case.required_stdout {
            assert!(
                out.contains(needle),
                "expected {:?} in stdout for {}:\nSTDOUT:\n{}\nSTDERR:\n{}",
                needle,
                case.rel_path,
                out,
                err
            );
        }
    }
}

#[test]
fn bounded_counter_examples_verify_with_expected_outcomes() {
    let cases: [(&str, i32, &[&str]); 2] = [
        (
            "examples/model_interop/bounded_counter_refuted.mm",
            1,
            &[
                "failure triage for 'increment'",
                "outcome: refuted",
                "violated clause: ensures `result <= 3`",
                "n = 3",
            ],
        ),
        (
            "examples/model_interop/bounded_counter_verified.mm",
            0,
            &["'init_counter': verified", "'increment': verified"],
        ),
    ];
    for (path, code, expected) in cases {
        let dir = tempfile::tempdir().expect("create verification directory");
        let source = repo_root().join(path);
        let fixture = dir.path().join(source.file_name().expect("fixture name"));
        fs::copy(source, &fixture).expect("copy example into its own cache directory");
        let output = run_verify(
            fixture.to_str().expect("utf8 fixture path"),
            dir.path(),
            &[],
        );
        let out = stdout(&output);
        let err = stderr(&output);
        assert_eq!(output.status.code(), Some(code), "{path}:\n{out}\n{err}");
        for needle in expected {
            assert!(
                out.contains(needle),
                "{path}: missing {needle:?}\n{out}\n{err}"
            );
        }
    }
}

#[test]
fn scalar_beachhead_refuted_examples_emit_replayable_repro_artifacts() {
    for (rel_path, stem, expected_atom) in [
        (
            "examples/scalar_beachhead/withdraw_refuted.mm",
            "withdraw_refuted",
            "withdraw",
        ),
        (
            "examples/scalar_beachhead/clamp_refuted.mm",
            "clamp_refuted",
            "clamp",
        ),
    ] {
        let dir = tempfile::Builder::new()
            .prefix(&format!("u8-repro-{stem}-"))
            .tempdir()
            .expect("create tempdir");

        let output = run_verify(rel_path, dir.path(), &["--emit", "repro"]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "expected exit 1 for {rel_path} with --emit repro"
        );

        let repro_json_path = dir.path().join(format!("{stem}.repro.json"));
        let repro_mm_path = dir.path().join(format!("{stem}.repro.mm"));
        assert!(
            repro_json_path.is_file(),
            "missing repro json artifact for {rel_path}"
        );
        assert!(
            repro_mm_path.is_file(),
            "missing repro .mm fixture for {rel_path}"
        );

        let repro_json: Value =
            serde_json::from_str(&fs::read_to_string(&repro_json_path).expect("read repro json"))
                .expect("parse repro json");
        assert_eq!(
            repro_json["schema"].as_str(),
            Some("mumei.counterexample_repro/v1")
        );
        assert_eq!(repro_json["atom_name"].as_str(), Some(expected_atom));
        assert!(
            repro_json["epistemic_boundary"]
                .as_str()
                .unwrap_or_default()
                .contains("not a deductive proof"),
            "repro json must record epistemic boundary"
        );

        let replay = mumei_command(dir.path())
            .args([
                "verify",
                repro_mm_path.to_str().expect("utf8 repro mm path"),
                "--report-dir",
                dir.path().to_str().expect("utf8 report dir"),
            ])
            .output()
            .expect("replay repro fixture");
        assert_eq!(
            replay.status.code(),
            Some(1),
            "replayed counterexample fixture {stem}.repro.mm should fail verification"
        );
    }
}

#[test]
fn browser_page_data_matches_disk_examples_and_boundaries() {
    let root = repo_root();
    let html_path = root.join("docs/scalar-examples/index.html");
    let html = fs::read_to_string(&html_path).expect("read docs/scalar-examples/index.html");

    let start_marker = r#"<script id="scalar-examples-data" type="application/json">"#;
    let start = html
        .find(start_marker)
        .expect("scalar-examples-data script tag present")
        + start_marker.len();
    let end = html[start..]
        .find("</script>")
        .expect("closing script tag present")
        + start;
    let json_text = html[start..end].trim();
    let examples: Vec<Value> =
        serde_json::from_str(json_text).expect("parse embedded scalar-examples-data JSON");

    assert_eq!(examples.len(), 4, "expected 4 scalar beachhead examples");

    let ids: Vec<&str> = examples
        .iter()
        .map(|ex| ex["id"].as_str().expect("example id"))
        .collect();
    assert_eq!(ids, vec!["withdraw", "safe-div", "clamp", "contradictory"]);

    for ex in &examples {
        for mode in ["refuted", "verified"] {
            let entry = &ex[mode];
            let rel_file = entry["file"].as_str().expect("file path");
            let on_disk = fs::read_to_string(root.join(rel_file))
                .unwrap_or_else(|e| panic!("failed to read {rel_file}: {e}"));
            let embedded_code = entry["code"].as_str().expect("embedded code");
            assert_eq!(
                embedded_code, on_disk,
                "browser page code for {rel_file} drifted from file on disk"
            );

            let expected_exit = if mode == "refuted" { 1 } else { 0 };
            assert_eq!(
                entry["exitCode"].as_i64(),
                Some(expected_exit),
                "unexpected exitCode in HTML data for {rel_file}"
            );

            let output_snippet = entry["output"].as_str().expect("output snippet");
            assert!(
                output_snippet
                    .contains("[scope: i64=int/unbounded, f64=exact-rational, effects=none]"),
                "HTML output snippet for {rel_file} must state solver scope"
            );
            assert!(
                output_snippet.contains("not established:"),
                "HTML output snippet for {rel_file} must state what is not established"
            );
            assert!(
                !entry["established"].as_str().unwrap_or_default().is_empty(),
                "HTML entry for {rel_file} must explain what is established"
            );
            assert!(
                !entry["notEstablished"]
                    .as_str()
                    .unwrap_or_default()
                    .is_empty(),
                "HTML entry for {rel_file} must explain what is NOT established"
            );
        }
    }
}

fn extract_markdown_links(content: &str) -> Vec<String> {
    let mut links = Vec::new();
    let bytes = content.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b']' && i + 1 < bytes.len() && bytes[i + 1] == b'(' {
            let start = i + 2;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b')' {
                end += 1;
            }
            if end < bytes.len() {
                let target = content[start..end].trim();
                if !target.is_empty() {
                    links.push(target.to_string());
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    links
}

#[test]
fn scalar_examples_doc_links_resolve() {
    let root = repo_root();
    let md_files = [
        "README.md",
        "examples/scalar_beachhead/README.md",
        "docs/EXAMPLES.md",
        "docs/MODEL_INTEROP.md",
        "docs/README.md",
    ];

    for rel_md in md_files {
        let md_path = root.join(rel_md);
        let content =
            fs::read_to_string(&md_path).unwrap_or_else(|e| panic!("failed to read {rel_md}: {e}"));
        let base_dir = md_path.parent().expect("markdown parent dir");

        let links = extract_markdown_links(&content);
        if rel_md == "docs/README.md" {
            assert!(links.iter().any(|target| {
                target == "https://github.com/mumei-lang/mumei/blob/develop/docs/MODEL_INTEROP.md"
            }), "documentation hub must link to MODEL_INTEROP.md");
        }

        for target in links {
            if let Some(repo_rel) = target
                .strip_prefix("https://github.com/mumei-lang/mumei/blob/develop/")
                .or_else(|| {
                    target.strip_prefix("https://github.com/mumei-lang/mumei/tree/develop/")
                })
            {
                let clean = repo_rel.split('#').next().unwrap_or(repo_rel);
                let resolved = root.join(clean);
                assert!(
                    resolved.exists(),
                    "broken GitHub repo link in {rel_md}: {target} (expected {resolved:?})"
                );
            } else if target.starts_with("https://")
                || target.starts_with("http://")
                || target.starts_with('#')
                || target.starts_with("mailto:")
            {
                continue;
            } else {
                let clean = target.split('#').next().unwrap_or(&target);
                if clean.is_empty() {
                    continue;
                }
                let resolved = base_dir.join(clean);
                assert!(
                    resolved.exists(),
                    "broken relative link in {rel_md}: {target} (expected {resolved:?})"
                );
            }
        }
    }

    // Verify GitHub links inside docs/scalar-examples/index.html resolve on disk.
    let html_path = root.join("docs/scalar-examples/index.html");
    let html = fs::read_to_string(&html_path).expect("read HTML");
    for prefix in [
        "https://github.com/mumei-lang/mumei/blob/develop/",
        "https://github.com/mumei-lang/mumei/tree/develop/",
    ] {
        let mut search_from = 0;
        while let Some(pos) = html[search_from..].find(prefix) {
            let start = search_from + pos + prefix.len();
            let end = html[start..]
                .find(['"', '\'', ' ', '<', '>'])
                .map(|o| start + o)
                .unwrap_or(html.len());
            let rel = html[start..end].split('#').next().unwrap_or("");
            if !rel.is_empty() {
                let resolved = root.join(rel);
                assert!(
                    resolved.exists(),
                    "broken GitHub link in docs/scalar-examples/index.html: {prefix}{rel}"
                );
            }
            search_from = end;
        }
    }
}
