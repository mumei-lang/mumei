use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const VERIFIED: &str = r#"
atom identity(x: i64) -> i64
    requires: x > 0;
    ensures: result > 0;
    body: x;
"#;

const ASSUMED: &str = r#"
atom positive(x: i64) -> i64
    requires assume: x > 0;
    ensures: result > 0;
    body: x;
"#;

fn run_verify(dir: &Path, source: &str, expected_code: i32) -> Value {
    std::fs::write(dir.join("input.mm"), source).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_mumei"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MUMEI_") {
            command.env_remove(name);
        }
    }
    let output = command
        .args(["verify", "--json", "--report-dir", ".", "input.mm"])
        .current_dir(dir)
        .env("HOME", dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(expected_code),
        "{stdout}\n{stderr}"
    );
    let payload: Value = serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!("expected one JSON document ({error}):\n{stdout}\n{stderr}")
    });
    assert_eq!(payload["exit_code"], expected_code, "{payload}");
    payload
}

fn verify(source: &str, expected_code: i32) -> Value {
    run_verify(tempfile::tempdir().unwrap().path(), source, expected_code)
}

fn assert_passed(payload: &Value) {
    assert_eq!(payload["status"], "success", "{payload}");
    assert_eq!(payload["outcome_class"], "passed", "{payload}");
}

fn assumed_requires() -> Value {
    json!({
        "kind": "requires",
        "mode": "assume",
        "clause": "x > 0",
        "impact": "is a body assumption and not a caller obligation",
    })
}

#[test]
fn ordinary_verified_atom_has_empty_boundaries_and_keeps_legacy_report() {
    let payload = verify(VERIFIED, 0);
    assert_passed(&payload);
    assert_eq!(payload["atom"], "identity");
    assert_eq!(payload["ensures_outcomes"][0]["clause"], "result > 0");
    assert_eq!(payload["ensures_outcomes"][0]["outcome"], "proved");
    assert_eq!(payload["diagnostics"], json!([]));
    assert_eq!(payload["warnings"], json!([]));
    assert_eq!(
        payload["trust_boundaries"],
        json!({
            "schema_version": "mumei.verify-trust-boundaries/v1",
            "has_boundaries": false,
            "caller_trustworthy": true,
            "counts": {
                "unverified_declared": 0,
                "trusted_atoms": 0,
                "clause_mode_overrides": 0,
                "assumed_requires": 0,
                "checked_requires": 0,
                "assumed_ensures": 0,
                "checked_ensures": 0
            },
            "atoms": []
        })
    );
}

#[test]
fn assumed_precondition_is_reported_without_changing_success() {
    let payload = verify(ASSUMED, 0);
    assert_passed(&payload);
    assert_eq!(payload["ensures_outcomes"][0]["outcome"], "proved");
    assert_eq!(payload["diagnostics"], json!([]));
    assert_eq!(payload["warnings"], json!([]));
    let boundaries = &payload["trust_boundaries"];
    assert_eq!(boundaries["has_boundaries"], true);
    assert_eq!(boundaries["caller_trustworthy"], false);
    assert_eq!(boundaries["counts"]["assumed_requires"], 1);
    assert_eq!(
        boundaries["atoms"],
        json!([{
            "atom": "positive",
            "trust_level": "verified",
            "caller_trustworthy": false,
            "clause_boundaries": [assumed_requires()],
        }])
    );
}

#[test]
fn declared_trust_levels_are_separate_from_contract_verdicts() {
    for (trust, count) in [
        ("unverified", "unverified_declared"),
        ("trusted", "trusted_atoms"),
    ] {
        let payload = verify(&format!("{trust} {}", VERIFIED.trim_start()), 0);
        if trust == "unverified" {
            assert_passed(&payload);
            assert_eq!(payload["ensures_outcomes"][0]["outcome"], "proved");
        } else {
            assert_eq!(payload["status"], "trusted");
            assert_eq!(payload["outcome_class"], "passed");
        }
        let boundaries = &payload["trust_boundaries"];
        assert_eq!(boundaries["has_boundaries"], true);
        assert_eq!(boundaries["caller_trustworthy"], false);
        assert_eq!(boundaries["counts"][count], 1);
        assert_eq!(boundaries["counts"]["clause_mode_overrides"], 0);
        assert_eq!(
            boundaries["atoms"],
            json!([{
                "atom": "identity",
                "trust_level": trust,
                "caller_trustworthy": false,
                "clause_boundaries": [],
            }])
        );
    }
}

#[test]
fn checked_clauses_do_not_lower_caller_trust_but_assumed_ensures_do() {
    let checks = r#"
atom checks(x: i64) -> i64
    requires check: x > 0;
    ensures check: result == x;
    body: x;
"#;
    let payload = verify(checks, 0);
    assert_passed(&payload);
    let boundaries = &payload["trust_boundaries"];
    assert_eq!(boundaries["has_boundaries"], true);
    assert_eq!(boundaries["caller_trustworthy"], true);
    assert_eq!(boundaries["atoms"][0]["caller_trustworthy"], true);
    assert_eq!(boundaries["counts"]["checked_requires"], 1);
    assert_eq!(boundaries["counts"]["checked_ensures"], 1);
    assert_eq!(boundaries["counts"]["clause_mode_overrides"], 2);
    assert_eq!(
        boundaries["atoms"][0]["clause_boundaries"],
        json!([
            {
                "kind": "requires",
                "mode": "check",
                "clause": "x > 0",
                "impact": "is a caller obligation and not a body assumption",
            },
            {
                "kind": "ensures",
                "mode": "check",
                "clause": "result == x",
                "impact": "is a body proof obligation and not a caller assumption",
            }
        ])
    );

    let payload = verify(
        &format!("{checks}\natom assumes() -> i64 ensures assume: result > 0; body: 0;"),
        0,
    );
    let boundaries = &payload["trust_boundaries"];
    assert_eq!(boundaries["caller_trustworthy"], false);
    assert_eq!(boundaries["counts"]["assumed_ensures"], 1);
    assert_eq!(boundaries["atoms"][0]["caller_trustworthy"], true);
    assert_eq!(boundaries["atoms"][1]["caller_trustworthy"], false);
    assert_eq!(
        boundaries["atoms"][1]["clause_boundaries"],
        json!([{
            "kind": "ensures",
            "mode": "assume",
            "clause": "result > 0",
            "impact": "is a caller assumption and not a body proof obligation",
        }])
    );
}

#[test]
fn boundaries_cover_earlier_atoms_not_just_the_last_report() {
    let payload = verify(
        &format!(
            "unverified {}\n{ASSUMED}\n{VERIFIED}",
            ASSUMED.trim_start().replace("positive", "legacy")
        ),
        0,
    );
    assert_passed(&payload);
    assert_eq!(payload["atom"], "identity");
    let boundaries = &payload["trust_boundaries"];
    assert_eq!(boundaries["caller_trustworthy"], false);
    assert_eq!(boundaries["counts"]["unverified_declared"], 1);
    assert_eq!(boundaries["counts"]["assumed_requires"], 2);
    assert_eq!(
        boundaries["atoms"],
        json!([
            {
                "atom": "legacy",
                "trust_level": "unverified",
                "caller_trustworthy": false,
                "clause_boundaries": [assumed_requires()],
            },
            {
                "atom": "positive",
                "trust_level": "verified",
                "caller_trustworthy": false,
                "clause_boundaries": [assumed_requires()],
            }
        ])
    );
}

#[test]
fn impl_method_boundaries_use_qualified_names() {
    let payload = verify(
        &format!(
            "struct Counter {{ n: i64 }}\nimpl Counter {{ unverified {} }}\n{VERIFIED}",
            ASSUMED.trim_start()
        ),
        0,
    );
    assert_passed(&payload);
    let boundaries = &payload["trust_boundaries"];
    assert_eq!(boundaries["counts"]["unverified_declared"], 1);
    assert_eq!(boundaries["counts"]["assumed_requires"], 1);
    assert_eq!(
        boundaries["atoms"],
        json!([{
            "atom": "Counter::positive",
            "trust_level": "unverified",
            "caller_trustworthy": false,
            "clause_boundaries": [assumed_requires()],
        }])
    );
}

#[test]
fn refuted_contract_remains_failed_and_keeps_boundaries() {
    let payload = verify(&ASSUMED.replace("body: x;", "body: 0;"), 1);
    assert_eq!(payload["status"], "failed");
    assert_eq!(payload["outcome_class"], "refuted");
    assert_eq!(
        payload["trust_boundaries"]["atoms"][0]["clause_boundaries"],
        json!([assumed_requires()])
    );
}

#[test]
fn aggregate_inconclusive_result_keeps_boundaries() {
    let payload = verify(
        &format!(
            "{ASSUMED}\natom finite(p: i64) -> i64 requires: p > 0; \
             ensures: ff_eq(result, 0, p); body: ff_zero(p);"
        ),
        3,
    );
    assert_eq!(payload["status"], "inconclusive");
    assert_eq!(payload["outcome_class"], "unsupported_fragment");
    assert_eq!(payload["verified"], 1);
    assert_eq!(payload["failed"], 0);
    assert_eq!(payload["unverifiable"], 0);
    assert_eq!(
        payload["trust_boundaries"]["atoms"][0]["clause_boundaries"],
        json!([assumed_requires()])
    );
}

#[test]
fn cached_report_still_contains_boundaries() {
    let dir = tempfile::tempdir().unwrap();
    let cold = run_verify(dir.path(), ASSUMED, 0);
    let warm = run_verify(dir.path(), ASSUMED, 0);
    assert_passed(&cold);
    assert_passed(&warm);
    assert_ne!(cold["reason"], "Verified (cached, unchanged)");
    assert_eq!(warm["reason"], "Verified (cached, unchanged)");
    assert_eq!(warm["trust_boundaries"], cold["trust_boundaries"]);
    assert_eq!(warm["trust_boundaries"]["counts"]["assumed_requires"], 1);
}
