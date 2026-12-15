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
