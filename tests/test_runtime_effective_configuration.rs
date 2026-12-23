use mumei_core::proof_cert::{refresh_certificate_integrity, ProofCertificate};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const SOURCE: &str = r#"
atom clamp_low(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 0;
  body: x;
"#;

fn fixture_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mumei_runtime_effective_config_{}_{}",
        name,
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale fixture dir");
    }
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    dir
}

fn run_verify_cert_emit(
    cwd: &Path,
    source_path: &Path,
    cert_path: &Path,
    extra_args: &[&str],
    extra_envs: &[(&str, &str)],
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
    cmd.arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(cert_path)
        .args(extra_args)
        .arg(source_path)
        .current_dir(cwd);
    for key in [
        "MUMEI_ORCHESTRATION_ACTIVE",
        "MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS",
        "MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS",
        "MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB",
        "MUMEI_ORCHESTRATION_CACHE_POLICY",
        "MUMEI_ORCHESTRATION_TASK_ID_SOURCE",
        "MUMEI_VERIFICATION_TIMEOUT_MS",
        "MUMEI_SOLVER_CACHE_SCOPE",
        "MUMEI_NO_QUERY_CACHE",
    ] {
        cmd.env_remove(key);
    }
    for (key, value) in extra_envs {
        cmd.env(key, value);
    }
    cmd.output().expect("run mumei verify --proof-cert")
}

fn run_verify_cert_check(
    cert_path: &Path,
    source_path: &Path,
    runtime_policy: Option<&Path>,
) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mumei"));
    cmd.arg("verify-cert")
        .arg(cert_path)
        .arg(source_path)
        .arg("--json")
        .current_dir(env!("CARGO_MANIFEST_DIR"));
    if let Some(policy) = runtime_policy {
        cmd.arg("--runtime-policy").arg(policy);
    }
    cmd.output().expect("run mumei verify-cert --json")
}

fn parse_cert_json(cert_path: &Path) -> Value {
    let raw = std::fs::read_to_string(cert_path).expect("read cert json");
    serde_json::from_str(&raw).expect("parse cert json")
}

fn parse_stdout_json(output: &Output) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|err| {
        panic!(
            "failed to parse stdout as JSON: {err}\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn find_surface<'a>(runtime: &'a Value, canonical_id: &str) -> &'a Value {
    runtime["surface_inputs"]
        .as_array()
        .expect("surface_inputs array")
        .iter()
        .find(|entry| entry["canonical_id"].as_str() == Some(canonical_id))
        .unwrap_or_else(|| panic!("missing surface_input {canonical_id}"))
}

fn write_rewritten_cert(cert_path: &Path, mutated: &Value) {
    let mut cert: ProofCertificate =
        serde_json::from_value(mutated.clone()).expect("deserialize mutated ProofCertificate");
    refresh_certificate_integrity(&mut cert);
    std::fs::write(
        cert_path,
        serde_json::to_string_pretty(&cert).expect("serialize cert"),
    )
    .expect("write mutated cert");
}

#[test]
fn emit_and_verify_explicit_cli_vs_default_and_policy_match() {
    let dir = fixture_dir("cli_vs_default");
    let source_path = dir.join("sample.mm");
    let cert_path = dir.join("sample.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    let verify_out = run_verify_cert_emit(
        &dir,
        &source_path,
        &cert_path,
        &["--solver-timeout", "2500", "--bitvec-i64"],
        &[("OPENAI_API_KEY", "sk-sentinel-never-leak-2046")],
    );
    assert!(
        verify_out.status.success(),
        "verify failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&verify_out.stdout),
        String::from_utf8_lossy(&verify_out.stderr)
    );

    let cert_raw = std::fs::read_to_string(&cert_path).expect("read cert raw");
    assert!(
        !cert_raw.contains("sk-sentinel-never-leak-2046"),
        "secret sentinel must never appear in certificate"
    );

    let cert_json: Value = serde_json::from_str(&cert_raw).expect("parse cert");
    let runtime = &cert_json["runtime_effective_configuration"];
    assert_eq!(
        runtime["schema"].as_str(),
        Some("mumei.runtime-effective-configuration/v1")
    );
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.solver_timeout")["provenance_kind"].as_str(),
        Some("explicit_cli")
    );
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.solver_timeout")["value"]["value"].as_u64(),
        Some(2500)
    );
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.bitvec_i64")["provenance_kind"].as_str(),
        Some("explicit_cli")
    );
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.ieee754_f64")["provenance_kind"].as_str(),
        Some("default")
    );
    assert_eq!(
        runtime["atoms"][0]["solver_timeout"]["base_ms"].as_u64(),
        Some(2500)
    );
    assert_eq!(
        runtime["atoms"][0]["solver_execution"]["fresh_solver_invocation"].as_bool(),
        Some(true)
    );
    assert_eq!(
        runtime["atoms"][0]["semantic_model"]["integer_encoding"]["value"]["value"].as_str(),
        Some("bv64")
    );

    // verify-cert without policy passes and reports runtime validation valid.
    let check_out = run_verify_cert_check(&cert_path, &source_path, None);
    assert!(
        check_out.status.success(),
        "verify-cert failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&check_out.stdout),
        String::from_utf8_lossy(&check_out.stderr)
    );
    let report = parse_stdout_json(&check_out);
    assert_eq!(
        report["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("valid")
    );

    // Matching policy passes.
    let ok_policy_path = dir.join("ok-policy.json");
    std::fs::write(
        &ok_policy_path,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "surface_value",
                    "canonical_id": "mumei.cli.verify.bitvec_i64",
                    "value": true,
                    "provenance_any_of": ["explicit_cli"]
                },
                {
                    "kind": "atom_execution",
                    "atom_index": 0,
                    "fresh_solver_invocation": true,
                    "execution_state": "resolved"
                },
                {
                    "kind": "atom_timeout",
                    "atom_index": 0,
                    "base_ms": 2500,
                    "multiplier": 1,
                    "effective_ms": 2500
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let ok_out = run_verify_cert_check(&cert_path, &source_path, Some(&ok_policy_path));
    assert!(
        ok_out.status.success(),
        "matching policy failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_report = parse_stdout_json(&ok_out);
    assert_eq!(
        ok_report["runtime_policy_verification"]["status"].as_str(),
        Some("accepted")
    );

    // Violated policy fails closed.
    let bad_policy_path = dir.join("bad-policy.json");
    std::fs::write(
        &bad_policy_path,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "atom_timeout",
                    "atom_index": 0,
                    "base_ms": 1000,
                    "multiplier": 1,
                    "effective_ms": 1000
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let bad_out = run_verify_cert_check(&cert_path, &source_path, Some(&bad_policy_path));
    assert!(
        !bad_out.status.success(),
        "violated policy must fail closed"
    );
    let bad_report = parse_stdout_json(&bad_out);
    assert_eq!(
        bad_report["runtime_policy_verification"]["status"].as_str(),
        Some("rejected")
    );
}

#[test]
fn orchestration_timeout_applies_without_cli_and_ambient_env_is_not_integration_injection() {
    let dir = fixture_dir("orchestration_handoff");
    let source_path = dir.join("sample.mm");
    let cert_orch = dir.join("orch.proof-cert.json");
    let cert_cli_override = dir.join("cli_override.proof-cert.json");
    let cert_ambient = dir.join("ambient.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    let dir_orch = dir.join("orch");
    let dir_cli = dir.join("cli");
    let dir_ambient = dir.join("ambient");
    std::fs::create_dir_all(&dir_orch).unwrap();
    std::fs::create_dir_all(&dir_cli).unwrap();
    std::fs::create_dir_all(&dir_ambient).unwrap();

    // Explicit orchestration handoff applies MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS when --solver-timeout is absent.
    let orch_out = run_verify_cert_emit(
        &dir_orch,
        &source_path,
        &cert_orch,
        &[],
        &[
            ("MUMEI_ORCHESTRATION_ACTIVE", "1"),
            ("MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS", "4321"),
            ("MUMEI_ORCHESTRATION_WALL_CLOCK_TIMEOUT_MS", "9000"),
            ("MUMEI_ORCHESTRATION_MEMORY_LIMIT_MB", "512"),
            ("MUMEI_ORCHESTRATION_CACHE_POLICY", "miss"),
            ("MUMEI_ORCHESTRATION_TASK_ID_SOURCE", "caller_supplied"),
        ],
    );
    assert!(orch_out.status.success());
    let orch_runtime = &parse_cert_json(&cert_orch)["runtime_effective_configuration"];
    assert_eq!(
        orch_runtime["atoms"][0]["solver_timeout"]["base_ms"].as_u64(),
        Some(4321)
    );
    assert_eq!(
        find_surface(
            orch_runtime,
            "mumei.env.MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS"
        )["provenance_kind"]
            .as_str(),
        Some("integration_injection")
    );

    // Explicit CLI --solver-timeout overrides MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS.
    let cli_out = run_verify_cert_emit(
        &dir_cli,
        &source_path,
        &cert_cli_override,
        &["--solver-timeout", "3333"],
        &[
            ("MUMEI_ORCHESTRATION_ACTIVE", "1"),
            ("MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS", "4321"),
        ],
    );
    assert!(cli_out.status.success());
    let cli_runtime = &parse_cert_json(&cert_cli_override)["runtime_effective_configuration"];
    assert_eq!(
        cli_runtime["atoms"][0]["solver_timeout"]["base_ms"].as_u64(),
        Some(3333)
    );

    // Ambient compatibility env without MUMEI_ORCHESTRATION_ACTIVE=1 must NOT be classified as integration_injection,
    // and MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS without MUMEI_ORCHESTRATION_ACTIVE=1 must NOT alter effective timeout.
    let amb_out = run_verify_cert_emit(
        &dir_ambient,
        &source_path,
        &cert_ambient,
        &[],
        &[
            ("MUMEI_VERIFICATION_TIMEOUT_MS", "7777"),
            ("MUMEI_ORCHESTRATION_SOLVER_TIMEOUT_MS", "4321"),
        ],
    );
    assert!(amb_out.status.success());
    let amb_runtime = &parse_cert_json(&cert_ambient)["runtime_effective_configuration"];
    assert_eq!(
        find_surface(amb_runtime, "mumei.env.MUMEI_VERIFICATION_TIMEOUT_MS")["provenance_kind"]
            .as_str(),
        Some("environment")
    );
    assert_eq!(
        amb_runtime["atoms"][0]["solver_timeout"]["base_ms"].as_u64(),
        Some(10000)
    );
}

#[test]
fn project_cache_hit_is_not_promoted_to_fresh_solver_invocation() {
    let dir = fixture_dir("project_cache_reuse");
    let source_path = dir.join("sample.mm");
    let cert_first = dir.join("first.proof-cert.json");
    let cert_second = dir.join("second.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    let first_out = run_verify_cert_emit(&dir, &source_path, &cert_first, &[], &[]);
    assert!(first_out.status.success());
    let first_runtime = &parse_cert_json(&cert_first)["runtime_effective_configuration"];
    assert_eq!(
        first_runtime["atoms"][0]["solver_execution"]["fresh_solver_invocation"].as_bool(),
        Some(true)
    );

    let second_out = run_verify_cert_emit(&dir, &source_path, &cert_second, &[], &[]);
    assert!(second_out.status.success());
    let second_runtime = &parse_cert_json(&cert_second)["runtime_effective_configuration"];
    assert_eq!(
        second_runtime["atoms"][0]["solver_execution"]["fresh_solver_invocation"].as_bool(),
        Some(false)
    );
    assert_eq!(
        second_runtime["atoms"][0]["solver_execution"]["reuse_kind"].as_str(),
        Some("project_cache")
    );
    assert_eq!(
        second_runtime["atoms"][0]["cache_reuse"]["project_cache"]["outcome"].as_str(),
        Some("reused")
    );

    // A policy requiring fresh solver invocation rejects the cached certificate.
    let fresh_policy = dir.join("fresh-only.json");
    std::fs::write(
        &fresh_policy,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "atom_execution",
                    "atom_index": 0,
                    "fresh_solver_invocation": true,
                    "execution_state": "resolved"
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let check_cached = run_verify_cert_check(&cert_second, &source_path, Some(&fresh_policy));
    assert!(!check_cached.status.success());
    let report = parse_stdout_json(&check_cached);
    assert_eq!(
        report["runtime_policy_verification"]["status"].as_str(),
        Some("rejected")
    );
}

#[test]
fn trusted_atom_and_assumed_clause_report_different_evidence() {
    let dir = tempfile::tempdir().expect("create isolated project");
    for (name, source, status, result, fresh, assumed_clauses) in [
        ("checked", SOURCE, "verified", "unsat", true, json!([])),
        (
            "trusted",
            "trusted atom t() -> i64\n  requires: true;\n  ensures: result > 100;\n  body: 0;\n",
            "trusted",
            "skipped",
            false,
            json!([]),
        ),
        (
            "assumed",
            "atom a() -> i64\n  requires: true;\n  ensures assume: result > 100;\n  body: 0;\n",
            "verified",
            "unsat",
            true,
            json!(["ensures: result > 100"]),
        ),
    ] {
        let input = dir.path().join(format!("{name}.mm"));
        let cert_path = dir.path().join(format!("{name}.proof.json"));
        std::fs::write(&input, source).expect("write source");
        let output = run_verify_cert_emit(
            dir.path(),
            &input,
            &cert_path,
            &[],
            &[("MUMEI_QUERY_CACHE", "off")],
        );
        assert!(output.status.success(), "{name}: {output:?}");
        let cert = parse_cert_json(&cert_path);
        let atom = &cert["atoms"][0];
        assert_eq!(atom["status"], status);
        assert_eq!(atom["z3_check_result"], result);
        let clauses = atom.get("assumed_clauses").cloned().unwrap_or(json!([]));
        assert_eq!(clauses, assumed_clauses);
        assert_eq!(
            cert["runtime_effective_configuration"]["atoms"][0]["solver_execution"]
                ["fresh_solver_invocation"],
            fresh
        );
    }
}

#[test]
fn runtime_policy_can_pin_an_explicit_verifier_resource_limit() {
    let dir = fixture_dir("verifier_resource_limit");
    let source = dir.join("sample.mm");
    let cert = dir.join("proof.json");
    let policy = dir.join("policy.json");
    std::fs::write(&source, SOURCE).unwrap();

    let surface_id = "mumei.cli.verify.verifier_resource_limit";
    for limit in [None, Some("100000")] {
        let args = limit.map_or_else(Vec::new, |value| vec!["--verifier-resource-limit", value]);
        let output = run_verify_cert_emit(&dir, &source, &cert, &args, &[]);
        assert!(output.status.success(), "{output:?}");
        let payload = parse_cert_json(&cert);
        let runtime = &payload["runtime_effective_configuration"];
        if limit.is_some() {
            assert_eq!(find_surface(runtime, surface_id)["value"]["value"], 100000);
            assert_eq!(
                find_surface(runtime, surface_id)["provenance_kind"],
                "explicit_cli"
            );
        } else {
            assert!(!runtime["surface_inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|input| input["canonical_id"] == surface_id));
        }
        for (expected, accepted) in [(100000, limit.is_some()), (200000, false)] {
            std::fs::write(
                &policy,
                json!({
                    "schema": "mumei.runtime-consumer-policy/v1",
                    "requirements": [{
                        "kind": "surface_value",
                        "canonical_id": surface_id,
                        "value": expected,
                        "provenance_any_of": ["explicit_cli"]
                    }]
                })
                .to_string(),
            )
            .unwrap();
            let output = run_verify_cert_check(&cert, &source, Some(&policy));
            assert_eq!(output.status.success(), accepted, "{output:?}");
            let payload = parse_stdout_json(&output);
            assert_eq!(
                payload["runtime_effective_configuration_validation"]["status"],
                "valid"
            );
            assert_eq!(
                payload["runtime_policy_verification"]["status"],
                if accepted { "accepted" } else { "rejected" }
            );
        }
    }
}

#[test]
fn legacy_certificate_without_runtime_preserves_legacy_verify_but_fails_closed_under_policy() {
    let dir = fixture_dir("legacy_cert");
    let source_path = dir.join("sample.mm");
    let cert_path = dir.join("legacy.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    let out = run_verify_cert_emit(&dir, &source_path, &cert_path, &[], &[]);
    assert!(out.status.success());

    let mut cert_json = parse_cert_json(&cert_path);
    cert_json
        .as_object_mut()
        .unwrap()
        .remove("runtime_effective_configuration");
    write_rewritten_cert(&cert_path, &cert_json);

    // Without --runtime-policy: legacy cert still passes verify-cert.
    let legacy_ok = run_verify_cert_check(&cert_path, &source_path, None);
    assert!(
        legacy_ok.status.success(),
        "legacy cert without policy must still pass\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&legacy_ok.stdout),
        String::from_utf8_lossy(&legacy_ok.stderr)
    );
    let legacy_report = parse_stdout_json(&legacy_ok);
    assert_eq!(
        legacy_report["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("runtime_provenance_not_established")
    );

    // With --runtime-policy: legacy cert fails closed with not_established.
    let policy_path = dir.join("policy.json");
    std::fs::write(
        &policy_path,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "atom_execution",
                    "atom_index": 0,
                    "fresh_solver_invocation": true,
                    "execution_state": "resolved"
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let legacy_policy = run_verify_cert_check(&cert_path, &source_path, Some(&policy_path));
    assert!(!legacy_policy.status.success());
    let policy_report = parse_stdout_json(&legacy_policy);
    assert_eq!(
        policy_report["runtime_policy_verification"]["status"].as_str(),
        Some("not_established")
    );
}

#[test]
fn verify_cert_fails_closed_on_malformed_unknown_or_contradictory_runtime_metadata() {
    let dir = fixture_dir("fail_closed_validation");
    let source_path = dir.join("sample.mm");
    let base_cert_path = dir.join("base.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    let out = run_verify_cert_emit(&dir, &source_path, &base_cert_path, &[], &[]);
    assert!(out.status.success());
    let base_cert = parse_cert_json(&base_cert_path);

    // 1. Unsupported runtime schema version
    let mut bad_schema = base_cert.clone();
    bad_schema["runtime_effective_configuration"]["schema"] =
        json!("mumei.runtime-effective-configuration/v99");
    let bad_schema_path = dir.join("bad_schema.proof-cert.json");
    write_rewritten_cert(&bad_schema_path, &bad_schema);
    let res = run_verify_cert_check(&bad_schema_path, &source_path, None);
    assert!(!res.status.success());
    assert_eq!(
        parse_stdout_json(&res)["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("invalid")
    );

    // 2. Unknown canonical_id in surface_inputs
    let mut bad_surface = base_cert.clone();
    bad_surface["runtime_effective_configuration"]["surface_inputs"][0]["canonical_id"] =
        json!("mumei.cli.verify.nonexistent_surface_xyz");
    let bad_surface_path = dir.join("bad_surface.proof-cert.json");
    write_rewritten_cert(&bad_surface_path, &bad_surface);
    let res = run_verify_cert_check(&bad_surface_path, &source_path, None);
    assert!(!res.status.success());
    assert_eq!(
        parse_stdout_json(&res)["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("invalid")
    );

    // 3. Non-empty unmapped_evidence_affecting_surfaces
    let mut unmapped = base_cert.clone();
    unmapped["runtime_effective_configuration"]["coverage"]
        ["unmapped_evidence_affecting_surfaces"] = json!(["mumei.cli.verify.unmapped_flag"]);
    let unmapped_path = dir.join("unmapped.proof-cert.json");
    write_rewritten_cert(&unmapped_path, &unmapped);
    let res = run_verify_cert_check(&unmapped_path, &source_path, None);
    assert!(!res.status.success());
    assert_eq!(
        parse_stdout_json(&res)["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("invalid")
    );

    // 4. Semantic contradiction with evidence_generation (claims bitvec_i64 on int-verified cert)
    let mut contradicted = base_cert.clone();
    contradicted["runtime_effective_configuration"]["atoms"][0]["semantic_model"]
        ["integer_encoding"]["value"]["value"] = json!("bitvec_i64");
    let contradicted_path = dir.join("contradicted.proof-cert.json");
    write_rewritten_cert(&contradicted_path, &contradicted);
    let res = run_verify_cert_check(&contradicted_path, &source_path, None);
    assert!(!res.status.success());
    assert_eq!(
        parse_stdout_json(&res)["runtime_effective_configuration_validation"]["status"].as_str(),
        Some("invalid")
    );

    // 5. Unknown requirement kind in consumer runtime policy
    let bad_policy = dir.join("unknown-kind-policy.json");
    std::fs::write(
        &bad_policy,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "policy_id": "test.unknown_kind",
            "requirements": [
                {
                    "kind": "arbitrary_expression_dsl",
                    "expr": "true"
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let res = run_verify_cert_check(&base_cert_path, &source_path, Some(&bad_policy));
    assert!(!res.status.success());
    assert_eq!(
        parse_stdout_json(&res)["runtime_policy_verification"]["status"].as_str(),
        Some("invalid")
    );
}

#[test]
fn manifest_config_file_and_profile_expansion_provenance_are_distinguished() {
    let dir = fixture_dir("manifest_and_profile");
    let source_path = dir.join("sample.mm");
    let manifest_path = dir.join("mumei.toml");
    let cert_path = dir.join("sample.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");
    std::fs::write(
        &manifest_path,
        r#"[package]
name = "runtime-config-fixture"
version = "0.1.0"

[proof]
timeout_ms = 6100
"#,
    )
    .expect("write mumei.toml");

    let out = run_verify_cert_emit(
        &dir,
        &source_path,
        &cert_path,
        &["--profile", "strict"],
        &[],
    );
    assert!(
        out.status.success(),
        "verify with manifest+profile failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let runtime = &parse_cert_json(&cert_path)["runtime_effective_configuration"];
    assert_eq!(
        find_surface(runtime, "mumei.config.proof.timeout_ms")["provenance_kind"].as_str(),
        Some("config_file")
    );
    assert_eq!(
        find_surface(runtime, "mumei.config.proof.timeout_ms")["value"]["value"].as_u64(),
        Some(6100)
    );
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.profile")["provenance_kind"].as_str(),
        Some("explicit_cli")
    );
    // Pre-profile CLI input remains default/false while effective setting records profile_expansion.
    assert_eq!(
        find_surface(runtime, "mumei.cli.verify.bitvec_i64")["provenance_kind"].as_str(),
        Some("default")
    );
    let effective_strict_imports = runtime["effective_settings"]
        .as_array()
        .expect("effective_settings")
        .iter()
        .find(|entry| entry["facet_id"].as_str() == Some("trust_admission.strict_imports"))
        .expect("strict_imports effective setting");
    assert_eq!(
        effective_strict_imports["provenance_kind"].as_str(),
        Some("profile_expansion")
    );
    let effective_loop_detect = runtime["effective_settings"]
        .as_array()
        .expect("effective_settings")
        .iter()
        .find(|entry| entry["facet_id"].as_str() == Some("additional_assurance.loop_detection"))
        .expect("loop_detection effective setting");
    assert_eq!(
        effective_loop_detect["provenance_kind"].as_str(),
        Some("default")
    );
    assert_eq!(
        runtime["atoms"][0]["solver_timeout"]["base_ms"].as_u64(),
        Some(6100)
    );

    let check_out = run_verify_cert_check(&cert_path, &source_path, None);
    assert!(check_out.status.success());
    assert_eq!(
        parse_stdout_json(&check_out)["runtime_effective_configuration_validation"]["status"]
            .as_str(),
        Some("valid")
    );
}

#[test]
fn review_regression_guards_cover_policy_typing_cached_timeout_trusted_atoms_null_and_lanes() {
    let dir = fixture_dir("review_regressions");
    let source_path = dir.join("sample.mm");
    let cert_first = dir.join("first.proof-cert.json");
    let cert_cached = dir.join("cached.proof-cert.json");
    std::fs::write(&source_path, SOURCE).expect("write source");

    // 1. Fresh run + cached run
    assert!(
        run_verify_cert_emit(&dir, &source_path, &cert_first, &[], &[])
            .status
            .success()
    );
    assert!(
        run_verify_cert_emit(&dir, &source_path, &cert_cached, &[], &[])
            .status
            .success()
    );

    // BUG 0008: project-cache-only run must not report verify-query-cache as resolved.
    let cached_json = parse_cert_json(&cert_cached);
    let query_cache_lane = cached_json["runtime_effective_configuration"]["lanes"]
        .as_array()
        .expect("lanes")
        .iter()
        .find(|lane| lane["execution_lane_instance_id"].as_str() == Some("verify-query-cache"))
        .expect("verify-query-cache lane");
    assert_eq!(
        query_cache_lane["execution_state"].as_str(),
        Some("feature_not_executed")
    );

    // BUG 0002: cached atom has unresolved timeout and must not satisfy atom_timeout policy.
    let timeout_policy = dir.join("timeout-policy.json");
    std::fs::write(
        &timeout_policy,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "atom_timeout",
                    "atom_index": 0,
                    "base_ms": 10000,
                    "multiplier": 1,
                    "effective_ms": 10000
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let cached_timeout_res =
        run_verify_cert_check(&cert_cached, &source_path, Some(&timeout_policy));
    assert!(!cached_timeout_res.status.success());
    assert_eq!(
        parse_stdout_json(&cached_timeout_res)["runtime_policy_verification"]["status"].as_str(),
        Some("rejected")
    );

    // BUG 0001: non-array provenance_any_of must reject policy as invalid.
    let bad_prov_policy = dir.join("bad-prov-policy.json");
    std::fs::write(
        &bad_prov_policy,
        serde_json::to_string_pretty(&json!({
            "schema": "mumei.runtime-consumer-policy/v1",
            "requirements": [
                {
                    "kind": "surface_value",
                    "canonical_id": "mumei.cli.verify.bitvec_i64",
                    "value": false,
                    "provenance_any_of": "explicit_cli"
                }
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let bad_prov_res = run_verify_cert_check(&cert_first, &source_path, Some(&bad_prov_policy));
    assert!(!bad_prov_res.status.success());
    assert_eq!(
        parse_stdout_json(&bad_prov_res)["runtime_policy_verification"]["status"].as_str(),
        Some("invalid")
    );

    // BUG 0004: missing atom row in runtime.atoms must fail validation.
    let mut missing_atoms = parse_cert_json(&cert_first);
    missing_atoms["runtime_effective_configuration"]["atoms"] = json!([]);
    let missing_atoms_path = dir.join("missing-atoms.proof-cert.json");
    write_rewritten_cert(&missing_atoms_path, &missing_atoms);
    let missing_res = run_verify_cert_check(&missing_atoms_path, &source_path, None);
    assert!(!missing_res.status.success());
    assert_eq!(
        parse_stdout_json(&missing_res)["runtime_effective_configuration_validation"]["status"]
            .as_str(),
        Some("invalid")
    );

    // BUG 0006: explicit null runtime_effective_configuration must fail closed (not treated as legacy absent).
    let mut null_runtime = parse_cert_json(&cert_first);
    null_runtime["runtime_effective_configuration"] = Value::Null;
    let null_runtime_path = dir.join("null-runtime.proof-cert.json");
    std::fs::write(
        &null_runtime_path,
        serde_json::to_string_pretty(&null_runtime).unwrap(),
    )
    .unwrap();
    let null_res = run_verify_cert_check(&null_runtime_path, &source_path, None);
    assert!(!null_res.status.success());
    assert_eq!(
        parse_stdout_json(&null_res)["runtime_effective_configuration_validation"]["status"]
            .as_str(),
        Some("invalid")
    );

    // BUG 0003: trusted atom must not be recorded as fresh_solver_invocation: true.
    let trusted_dir = dir.join("trusted");
    std::fs::create_dir_all(&trusted_dir).unwrap();
    let trusted_src = trusted_dir.join("trusted.mm");
    let trusted_cert = trusted_dir.join("trusted.proof-cert.json");
    std::fs::write(
        &trusted_src,
        "trusted atom t() -> i64\n  requires: true;\n  ensures: result == 1;\n  body: 1;\n",
    )
    .unwrap();
    assert!(run_verify_cert_emit(
        &trusted_dir,
        &trusted_src,
        &trusted_cert,
        &["--property-based-test"],
        &[],
    )
    .status
    .success());
    let trusted_rt = &parse_cert_json(&trusted_cert)["runtime_effective_configuration"];
    assert_eq!(
        trusted_rt["atoms"][0]["solver_execution"]["fresh_solver_invocation"].as_bool(),
        Some(false)
    );
    assert_eq!(
        trusted_rt["atoms"][0]["solver_execution"]["execution_state"].as_str(),
        Some("not_applicable")
    );
    assert_eq!(
        trusted_rt["atoms"][0]["cache_reuse"]["project_cache"]["outcome"].as_str(),
        Some("miss")
    );
    assert_eq!(
        trusted_rt["atoms"][0]["property_based_test"]["execution_state"].as_str(),
        Some("resolved")
    );

    // BUG 0007: --property-based-test without explicit seed records the effective default seed.
    let pbt_dir = dir.join("pbt");
    std::fs::create_dir_all(&pbt_dir).unwrap();
    let pbt_cert = pbt_dir.join("pbt.proof-cert.json");
    assert!(run_verify_cert_emit(
        &pbt_dir,
        &source_path,
        &pbt_cert,
        &["--property-based-test"],
        &[],
    )
    .status
    .success());
    let pbt_rt = &parse_cert_json(&pbt_cert)["runtime_effective_configuration"];
    assert_eq!(
        pbt_rt["atoms"][0]["property_based_test"]["seed"]["kind"].as_str(),
        Some("integer")
    );
    assert_eq!(
        pbt_rt["atoms"][0]["property_based_test"]["seed"]["value"].as_u64(),
        Some(0x004d_554d_4549)
    );
}

#[test]
fn native_bundle_ignores_ambient_verification_timeout_env() {
    let dir = fixture_dir("native_bundle_ambient_timeout");
    let source_path = dir.join("main.mm");
    let out_dir = dir.join("bundle");
    std::fs::write(
        &source_path,
        "atom main() -> i64\n  requires: true;\n  ensures: result == 0;\n  body: 0;\n",
    )
    .expect("write source");

    let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .current_dir(&dir)
        .env("MUMEI_VERIFICATION_TIMEOUT_MS", "1")
        .args(["native-bundle", "build"])
        .arg(&source_path)
        .arg("--output")
        .arg(&out_dir)
        .output()
        .expect("run native-bundle build");
    assert!(
        output.status.success(),
        "native-bundle build should ignore ambient MUMEI_VERIFICATION_TIMEOUT_MS=1: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let record: Value = serde_json::from_str(
        &std::fs::read_to_string(out_dir.join("native-bundle.json"))
            .expect("read native-bundle.json"),
    )
    .expect("parse native-bundle.json");
    assert_eq!(
        record["settings"]["solver_timeout_ms"].as_u64(),
        Some(10000)
    );

    let cert: Value = serde_json::from_str(
        &std::fs::read_to_string(out_dir.join("proof-cert.json")).expect("read proof-cert.json"),
    )
    .expect("parse proof-cert.json");
    for atom in cert["atoms"].as_array().expect("atoms array") {
        assert!(
            atom.get("solver_process_metadata").is_none()
                || atom["solver_process_metadata"].is_null(),
            "native-bundle proof cert atom must not leak ambient solver_process_metadata: {atom}"
        );
    }

    // With non-timeout metadata (e.g. MUMEI_TASK_ID), varying ambient
    // MUMEI_VERIFICATION_TIMEOUT_MS must not change timeout_ms,
    // solver_config_fingerprint, cache_key, or the pinned native-bundle record.
    let out_task_a = dir.join("bundle-task-a");
    let out_task_b = dir.join("bundle-task-b");
    for (out, timeout_env) in [(&out_task_a, "1"), (&out_task_b, "25000")] {
        let out_run = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(&dir)
            .env("MUMEI_TASK_ID", "task-repro-2050")
            .env("MUMEI_VERIFICATION_TIMEOUT_MS", timeout_env)
            .args(["native-bundle", "build"])
            .arg(&source_path)
            .arg("--output")
            .arg(out)
            .output()
            .expect("run native-bundle build with MUMEI_TASK_ID");
        assert!(
            out_run.status.success(),
            "native-bundle build with MUMEI_TASK_ID failed: {}",
            String::from_utf8_lossy(&out_run.stderr)
        );
    }
    assert_eq!(
        std::fs::read(out_task_a.join("proof-cert.json")).expect("read task-a proof-cert"),
        std::fs::read(out_task_b.join("proof-cert.json")).expect("read task-b proof-cert"),
        "varying ignored MUMEI_VERIFICATION_TIMEOUT_MS must not alter proof-cert.json"
    );
    assert_eq!(
        std::fs::read(out_task_a.join("native-bundle.json")).expect("read task-a record"),
        std::fs::read(out_task_b.join("native-bundle.json")).expect("read task-b record"),
        "varying ignored MUMEI_VERIFICATION_TIMEOUT_MS must not alter native-bundle.json Build ID"
    );
}
