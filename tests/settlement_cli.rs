use std::process::Command;

mod std_proof_support;

fn mumei_verify(file: &str, certify: bool) -> std::process::Output {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let mut command = Command::new(bin);
    let proof = certify.then(|| std_proof_support::bundle_for("settlement"));
    if let Some((_, bundle)) = &proof {
        command.env("MUMEI_PROOF_BUNDLE", bundle);
    }
    command
        .arg("verify")
        .arg(file)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify {file}: {err}"))
}

#[test]
fn settlement_protocol_verifies() {
    let output = mumei_verify("tests/test_settlement.mm", true);
    assert!(
        output.status.success(),
        "settlement protocol should verify\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn settlement_hostile_direct_settle_fails_with_invalid_prestate() {
    let output = mumei_verify("tests/test_settlement_negative.mm", false);
    assert!(
        !output.status.success(),
        "direct settlement should fail verification"
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stdout}\n{stderr}");
    assert!(
        combined.contains("InvalidPreState") || combined.contains("Temporal effect violation"),
        "expected InvalidPreState/temporal effect error, got:\n{combined}"
    );
}
