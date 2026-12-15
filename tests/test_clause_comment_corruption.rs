use std::process::Command;

fn mumei_verify(file: &str) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_mumei");
    Command::new(bin)
        .arg("verify")
        .arg(file)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify {file}: {err}"))
}

fn combined(output: &std::process::Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn comment_eaten_semicolon_is_a_syntax_error_end_to_end() {
    // `//` is a line comment in mumei (there is no `//` division operator).
    // It eats the clause's terminating semicolon, and the clause collector
    // must fail closed instead of absorbing following atoms' clause text —
    // which used to corrupt the spec and misattribute lowering failures to
    // the division-shaped atom (`split_cents`).
    let output = mumei_verify("tests/test_clause_comment_corruption.mm");
    let out = combined(&output);
    assert!(
        !output.status.success(),
        "comment-corrupted clause must not verify:\n{out}"
    );
    assert!(
        out.contains("missing its terminating"),
        "error should explain the missing semicolon and the `//` cause:\n{out}"
    );
}

#[test]
fn lowering_failure_attributes_to_the_clause_owner() {
    // Same shape with multiplication instead of the comment-triggering `//`:
    // the unlowering clause in `post_payment` must be reported under
    // `post_payment`, never under the arithmetic-shaped atom before it.
    let output = mumei_verify("tests/test_clause_attribution_multiplication.mm");
    let out = combined(&output);
    assert!(
        !output.status.success(),
        "unlowering ensures must fail verification:\n{out}"
    );
    assert!(
        out.contains("post_payment"),
        "failure must name the clause owner:\n{out}"
    );
    assert!(
        !out.contains("atom 'split_cents'"),
        "failure must not be misattributed to the preceding atom:\n{out}"
    );
}

#[test]
fn hidden_terminator_does_not_swallow_an_ensures_clause() {
    let output = mumei_verify("tests/fixtures/atom_clause_swallows_ensures.mm");
    let out = combined(&output);
    assert!(!output.status.success(), "{out}");
    assert!(
        out.contains("missing its terminating `;` before `ensures` at 3:5")
            && out.contains("`//` line comment"),
        "{out}"
    );
}

const ATOM: &str = "atom matrix(_x: i64, _y: i64, _f: atom_ref(i64) -> i64) -> i64";
const REQUIRES: &str = "requires: _x >= 0";
const ENSURES: &str = "ensures: result == _x + 1";
const BODY: &str = "body: _x + 1";
const PROFILES: [Option<&str>; 3] = [None, Some("strict"), Some("audit")];

fn check_matrix_case(
    name: &str,
    profile: Option<&str>,
    clauses: &str,
    hidden_terminators: &[(usize, &str)],
) {
    let source = format!("{ATOM}\n{clauses}");
    let dir = tempfile::tempdir().expect("isolated verification directory");
    let input = dir.path().join("matrix.mm");
    std::fs::write(&input, &source).expect("write matrix fixture");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
    cmd.current_dir(dir.path()).args(["verify", "--json"]);
    if let Some(profile) = profile {
        cmd.args(["--profile", profile]);
    }
    let output = cmd.arg(input).output().expect("run matrix verification");
    let context = || {
        format!(
            "{name} (profile={}):\n{source}\n{}",
            profile.unwrap_or("default"),
            combined(&output)
        )
    };
    let (exit, status) = if hidden_terminators.is_empty() {
        (0, "success")
    } else {
        (4, "input_error")
    };
    assert_eq!(output.status.code(), Some(exit), "{}", context());
    let payload: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {}", context()));
    assert_eq!(payload["status"], status, "{}", context());
    assert_eq!(payload["exit_code"], exit, "{}", context());
    let output_text = combined(&output);
    for &(line, keyword) in hidden_terminators {
        let identified_hidden_terminator = output_text.contains(&format!(
            "missing its terminating `;` before `{keyword}` at {line}:5"
        )) && output_text.contains("`//` line comment");
        let expected_semicolon =
            output_text.contains(&format!("expected ;, found {keyword} at {line}:5"));
        assert!(
            identified_hidden_terminator || expected_semicolon,
            "{}",
            context()
        );
    }
}

#[test]
fn clause_comment_positions_across_profiles() {
    let clause_headers = [
        ("requires", "requires: _x >= 0"),
        ("ensures", r#"ensures "law // ; body: 0": result == _x + 1"#),
        ("body", BODY),
        ("invariant", "invariant: _x >= 0"),
        ("decreases", "decreases: _x"),
        ("effects", "effects: []"),
        ("effects", "effects: IO"),
        (
            "contract",
            "contract(_f): requires: x >= 0, ensures: result >= 0",
        ),
        ("consume", "consume _y"),
        ("cover", r#"cover "case // ; ensures: false": _x == 0"#),
        ("resources", "resources: []"),
        ("resources", "resources:"),
        ("semantics", "semantics: bitvec"),
        ("max_unroll", "max_unroll: 4"),
        ("str_bound", "str_bound: 8"),
        ("effect_pre", "effect_pre: {}"),
        ("effect_post", "effect_post: {}"),
    ];
    for profile in PROFILES {
        for (keyword, clause) in clause_headers {
            let (head, rest) = clause.split_once(' ').unwrap_or((clause, ""));
            let (preceding, quoted) = if keyword == "body" {
                (ENSURES, r#"ensures "law // ; body: 0": result == _x + 1"#)
            } else {
                (
                    REQUIRES,
                    r#"requires "domain // ; ensures: false": _x >= 0"#,
                )
            };
            let tail = match keyword {
                "body" => String::new(),
                "ensures" => format!("    {BODY};\n"),
                _ => format!("    {ENSURES};\n    {BODY};\n"),
            };
            let next_keyword = if keyword == "ensures" {
                "body"
            } else {
                "ensures"
            };
            for (position, clauses) in [
                (
                    "control",
                    format!("    {preceding};\n    {clause};\n{tail}"),
                ),
                (
                    "after terminator",
                    format!("    {preceding};\n    {clause}; // /* noise ; */\n{tail}"),
                ),
                (
                    "inside clause",
                    format!("    {preceding};\n    {head} // ;\n      {rest};\n{tail}"),
                ),
                (
                    "whole line",
                    format!("    {preceding};\n// ensures: false;\n    {clause};\n{tail}"),
                ),
                ("quoted //", format!("    {quoted};\n    {clause};\n{tail}")),
            ] {
                check_matrix_case(&format!("{position} / {clause}"), profile, &clauses, &[]);
            }
            check_matrix_case(
                &format!("hidden incoming terminator / {clause}"),
                profile,
                &format!("    {preceding} // ;\n    {clause};\n{tail}"),
                &[(3, keyword)],
            );
            if keyword == "body" {
                // The parser does not require a trailing semicolon on a body.
                check_matrix_case(
                    "optional body semicolon",
                    profile,
                    &format!("    {ENSURES};\n    {BODY} // ;\n"),
                    &[],
                );
                continue;
            }
            for (position, separator) in [("tail", " // ;"), ("line start", "\n// ;")] {
                let next_line = if position == "tail" { 4 } else { 5 };
                check_matrix_case(
                    &format!("hidden outgoing terminator ({position}) / {clause}"),
                    profile,
                    &format!("    {REQUIRES};\n    {clause}{separator}\n{tail}"),
                    &[(next_line, next_keyword)],
                );
            }
        }
    }
}

#[test]
fn chained_clause_comments_across_profiles() {
    for profile in PROFILES {
        check_matrix_case(
            "three terminated clauses before body",
            profile,
            &format!(
                "    {REQUIRES}; // domain\n    invariant: _x >= 0; // invariant\n    {ENSURES}; // guarantee\n    {BODY};\n"
            ),
            &[],
        );
        check_matrix_case(
            "three hidden terminators before body",
            profile,
            &format!(
                "    {REQUIRES} // ;\n    invariant: _x >= 0 // ;\n    {ENSURES} // ;\n    {BODY};\n"
            ),
            &[(3, "invariant"), (4, "ensures"), (5, "body")],
        );
    }
}

#[test]
#[ignore = "the lexer does not support /* ... */ comments"]
fn block_comment_terminators_across_profiles() {
    for profile in PROFILES {
        check_matrix_case(
            "block comment before real terminator",
            profile,
            &format!("    {REQUIRES} /* comment */;\n    {ENSURES};\n    {BODY};\n"),
            &[],
        );
        check_matrix_case(
            "terminator inside block comment",
            profile,
            &format!("    {REQUIRES} /* ; */\n    {ENSURES};\n    {BODY};\n"),
            &[(3, "ensures")],
        );
    }
}
