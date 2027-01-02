use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn mumei_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mumei")
}

fn fresh_dir(label: &str) -> PathBuf {
    let id = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "mumei-assurance-rendering-cli-{}-{}-{}",
        label,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn run_mumei(cwd: &Path, args: &[&str]) -> Output {
    Command::new(mumei_bin())
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run mumei binary")
}

fn read_json(path: &Path) -> Value {
    let bytes = fs::read(path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|err| panic!("parse {}: {err}", path.display()))
}

fn assert_no_absolute_paths(value: &Value, forbidden_prefix: &str) {
    match value {
        Value::String(text) => {
            assert!(
                !text.contains(forbidden_prefix),
                "leaked checkout/temp path '{forbidden_prefix}' in string '{text}'"
            );
        }
        Value::Array(items) => {
            for item in items {
                assert_no_absolute_paths(item, forbidden_prefix);
            }
        }
        Value::Object(map) => {
            for (key, val) in map {
                if key == "path" || key == "subject_module" {
                    if let Some(s) = val.as_str() {
                        assert!(
                            !s.starts_with('/'),
                            "key '{key}' must be relative, got '{s}'"
                        );
                    }
                }
                assert_no_absolute_paths(val, forbidden_prefix);
            }
        }
        _ => {}
    }
}

const SIMPLE_SOURCE: &str = r#"
atom increment(n: i64) -> i64
  requires: n >= 0;
  ensures: result == n + 1;
  effects: [];
  body: n + 1;
"#;

#[test]
fn default_claims_does_not_emit_assurance_rendering_and_verify_json_unchanged() {
    let dir = fresh_dir("default-no-rendering");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let verify_out = run_mumei(&dir, &["verify", "main.mm", "--json"]);
    assert_eq!(verify_out.status.code(), Some(0));
    let verify_json: Value =
        serde_json::from_slice(&verify_out.stdout).expect("parse verify --json");
    assert_eq!(verify_json["status"], "success");
    assert_eq!(verify_json["outcome_class"], "passed");
    assert!(verify_json.get("source_schema").is_none());

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
        ],
    );
    assert_eq!(
        claims_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&claims_out.stderr)
    );
    assert!(out_dir.join("claimbook.json").exists());
    assert!(out_dir.join("CLAIMBOOK.md").exists());
    assert!(!out_dir.join("assurance-rendering.json").exists());
    assert!(!String::from_utf8_lossy(&claims_out.stdout).contains("Assurance Rendering"));
}

#[test]
fn claims_emits_valid_rendering_for_all_three_audiences_with_verified_certificate() {
    let dir = fresh_dir("all-audiences");
    let source = dir.join("main.mm");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let verify_out = run_mumei(&dir, &["verify", "main.mm", "--proof-cert"]);
    assert_eq!(
        verify_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&verify_out.stderr)
    );

    for audience in ["machine", "practitioner", "adopter"] {
        let out_dir = dir.join(format!("out-{audience}"));
        let claims_out = run_mumei(
            &dir,
            &[
                "claims",
                "main.mm",
                "--out-dir",
                out_dir.to_str().expect("utf-8"),
                "--assurance-rendering",
                audience,
            ],
        );
        assert_eq!(
            claims_out.status.code(),
            Some(0),
            "audience={audience} stderr: {}",
            String::from_utf8_lossy(&claims_out.stderr)
        );
        assert!(String::from_utf8_lossy(&claims_out.stdout)
            .contains(&format!("Assurance Rendering ({audience})")));

        let claimbook = read_json(&out_dir.join("claimbook.json"));
        let rendering = read_json(&out_dir.join("assurance-rendering.json"));
        let claimbook_bytes = fs::read(out_dir.join("claimbook.json")).expect("read claimbook");
        let expected_sha = mumei_core::native_bundle::sha256(&claimbook_bytes);

        assert_eq!(rendering["schema"], "mumei.assurance-rendering/v1");
        assert_eq!(rendering["source_schema"], "mumei.assurance-matrix/v1");
        assert_eq!(rendering["audience"], audience);
        assert_eq!(rendering["subject_module"], "main.mm");
        assert_eq!(
            rendering["source"]["mapping_revision"],
            "mumei.assurance-rendering-map/v1"
        );
        assert_eq!(
            rendering["source"]["assurance_matrix_artifact"]["path"],
            "claimbook.json"
        );
        assert_eq!(
            rendering["source"]["assurance_matrix_artifact"]["sha256"],
            expected_sha
        );
        assert!(rendering["source"]["checker"]["name"].is_string());
        assert!(rendering["source"]["checker"]["version"].is_string());
        assert_eq!(
            rendering["by_state"],
            claimbook["assurance_matrix"]["by_state"]
        );

        let matrix_rows = claimbook["assurance_matrix"]["rows"]
            .as_array()
            .expect("matrix rows");
        let items = rendering["items"].as_array().expect("rendering items");
        assert_eq!(items.len(), matrix_rows.len());
        for (item, row) in items.iter().zip(matrix_rows.iter()) {
            assert_eq!(item["subject"], row["subject"]);
            assert_eq!(item["claim"], row["claim"]);
            assert_eq!(item["state"], row["state"]);
            assert!(!item["scope"]["non_established"]
                .as_array()
                .expect("non_established")
                .is_empty());
            assert!(!item["provenance"]
                .as_array()
                .expect("provenance")
                .is_empty());
            assert!(!item["presentation"]["next_actions"]
                .as_array()
                .expect("next_actions")
                .is_empty());
        }

        let source_item = items
            .iter()
            .find(|item| {
                item["subject"] == "increment"
                    && item["claim"] == "source_to_solver_or_kernel_obligation"
            })
            .expect("source obligation item");
        assert_eq!(source_item["state"], "deductively_established");
        assert_eq!(
            source_item["semantic_profile"]["schema"],
            "mumei.evidence-generation/v1"
        );
        assert_eq!(source_item["freshness"]["state"], "current");
        assert_eq!(source_item["freshness"]["certificate_integrity"], "match");

        if audience == "adopter" {
            assert_eq!(
                rendering["adoption"]["measured_effectiveness"][0]["classification"],
                "not_measured"
            );
        } else {
            assert!(rendering.get("adoption").is_none());
        }

        assert_no_absolute_paths(&rendering, dir.to_str().expect("utf-8"));
    }
}

#[test]
fn claims_rendering_preserves_stale_and_omits_semantic_profile_after_source_edit() {
    let dir = fresh_dir("stale-drift");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let verify_out = run_mumei(&dir, &["verify", "main.mm", "--proof-cert"]);
    assert_eq!(verify_out.status.code(), Some(0));

    // Modify source so the certificate drifts.
    let edited = SIMPLE_SOURCE.replace("body: n + 1;", "body: n + 2;");
    fs::write(&source, edited).expect("overwrite source");

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "practitioner",
        ],
    );
    assert_eq!(claims_out.status.code(), Some(0));

    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    assert_eq!(rendering["by_state"]["stale"], 1);
    let stale_item = rendering["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| {
            item["subject"] == "increment"
                && item["claim"] == "source_to_solver_or_kernel_obligation"
        })
        .expect("increment source row");
    assert_eq!(stale_item["state"], "stale");
    assert!(stale_item.get("semantic_profile").is_none());
    assert_eq!(stale_item["freshness"]["state"], "stale");
    assert_eq!(
        stale_item["presentation"]["next_actions"][0]["kind"],
        "refresh_evidence"
    );
}

#[test]
fn claims_rendering_preserves_assumed_and_unchecked_without_promotion() {
    let dir = fresh_dir("assumed-unchecked");
    let source = dir.join("mixed.mm");
    let out_dir = dir.join("out");
    fs::write(
        &source,
        r#"
trusted atom oracle(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= x;
  body: x;

atom caller(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 0;
  body: x;
"#,
    )
    .expect("write mixed source");

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "mixed.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(claims_out.status.code(), Some(0));

    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    let items = rendering["items"].as_array().expect("items");
    let oracle = items
        .iter()
        .find(|item| {
            item["subject"] == "oracle" && item["claim"] == "source_to_solver_or_kernel_obligation"
        })
        .expect("oracle row");
    assert_eq!(oracle["state"], "assumed");
    assert_eq!(oracle["assumptions"]["trusted_declaration"], true);

    let caller = items
        .iter()
        .find(|item| {
            item["subject"] == "caller" && item["claim"] == "source_to_solver_or_kernel_obligation"
        })
        .expect("caller row");
    assert_eq!(caller["state"], "unchecked");
    assert_eq!(caller["freshness"]["state"], "unchecked");
    assert_eq!(caller["freshness"]["certificate_integrity"], "absent");
}

#[test]
fn claims_rendering_under_format_md_writes_rendering_with_in_memory_matrix_digest() {
    let dir = fresh_dir("format-md");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--format",
            "md",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(claims_out.status.code(), Some(0));
    assert!(!out_dir.join("claimbook.json").exists());
    assert!(out_dir.join("CLAIMBOOK.md").exists());
    assert!(out_dir.join("assurance-rendering.json").exists());

    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    assert!(rendering["source"]["assurance_matrix_artifact"]
        .get("path")
        .is_none());
    let digest = rendering["source"]["assurance_matrix_artifact"]["sha256"]
        .as_str()
        .expect("sha256");
    assert_eq!(digest.len(), 64);
    assert!(digest.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn claims_rendering_preserves_failed_external_check_negative_signal() {
    let dir = fresh_dir("external-check-failed");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let artifact = dir.join("artifact.bin");
    let toolchain = dir.join("toolchain.txt");
    let options = dir.join("options.txt");
    let profile = dir.join("profile.txt");
    fs::write(&artifact, b"artifact-bytes").expect("write artifact");
    fs::write(&toolchain, b"toolchain-bytes").expect("write toolchain");
    fs::write(&options, b"options-bytes").expect("write options");
    fs::write(&profile, b"profile-bytes").expect("write profile");

    let claim_path = dir.join("external-claim.json");
    let claim_json = serde_json::json!({
        "schema": "mumei.external-check-claim/v1",
        "check": "translator_acceptance",
        "freshness_key": {
            "artifact_sha256": mumei_core::native_bundle::sha256(b"artifact-bytes"),
            "toolchain_sha256": mumei_core::native_bundle::sha256(b"toolchain-bytes"),
            "options_sha256": mumei_core::native_bundle::sha256(b"options-bytes"),
            "profile_sha256": mumei_core::native_bundle::sha256(b"profile-bytes"),
        },
        "provenance": {
            "report_sha256": "d".repeat(64),
        },
        "reported_outcome": "failed"
    });
    fs::write(&claim_path, claim_json.to_string()).expect("write external claim");

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--external-check-claim",
            claim_path.to_str().expect("utf-8"),
            artifact.to_str().expect("utf-8"),
            toolchain.to_str().expect("utf-8"),
            options.to_str().expect("utf-8"),
            profile.to_str().expect("utf-8"),
            "--assurance-rendering",
            "practitioner",
        ],
    );
    assert_eq!(
        claims_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&claims_out.stderr)
    );

    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    let ext = rendering["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["claim"] == "external_check")
        .expect("external_check row");
    assert_eq!(ext["state"], "identity_only");
    assert_eq!(ext["external_check"]["reported_outcome"], "failed");
    let non_est = ext["scope"]["non_established"]
        .as_array()
        .expect("non_established")
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    assert!(non_est.contains("failed"), "non_established: {non_est}");
    assert!(non_est.contains("revalid"), "non_established: {non_est}");
}

#[test]
fn claims_rendering_preserves_weak_controls_signal() {
    let dir = fresh_dir("weak-controls");
    let source = dir.join("weak.mm");
    let out_dir = dir.join("out");
    fs::write(
        &source,
        r#"
atom weak_inc(n: i64) -> i64
  requires: n >= 0;
  ensures: result >= 0;
  effects: [];
  body: n + 1;
"#,
    )
    .expect("write weak source");

    let claims_out = run_mumei(
        &dir,
        &[
            "claims",
            "weak.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--controls",
            "--assurance-rendering",
            "practitioner",
        ],
    );
    assert_eq!(
        claims_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&claims_out.stderr)
    );

    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    let ctrl = rendering["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["claim"] == "negative_controls")
        .expect("negative_controls row");
    assert_eq!(ctrl["state"], "heuristic");
    assert!(ctrl["negative_controls"]["survived"].as_u64().unwrap_or(0) > 0);
    let non_est = ctrl["scope"]["non_established"]
        .as_array()
        .expect("non_established")
        .iter()
        .filter_map(|v| v.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    assert!(non_est.contains("surviv"), "non_established: {non_est}");
}

#[test]
fn claims_rendering_rejects_invalid_audience_and_output_aliasing() {
    let dir = fresh_dir("invalid-usage");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::create_dir_all(&out_dir).expect("create out_dir");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let bad_audience = run_mumei(
        &dir,
        &["claims", "main.mm", "--assurance-rendering", "executive"],
    );
    assert_eq!(bad_audience.status.code(), Some(2));

    let rendering_path = out_dir.join("assurance-rendering.json");
    fs::write(&rendering_path, b"{}").expect("seed existing rendering file");
    let aliased = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
            "--external-check-claim",
            rendering_path.to_str().expect("utf-8"),
            source.to_str().expect("utf-8"),
            source.to_str().expect("utf-8"),
            source.to_str().expect("utf-8"),
            source.to_str().expect("utf-8"),
        ],
    );
    assert_eq!(aliased.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&aliased.stderr).contains("assurance-rendering.json"));

    let cert_aliased = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--cert",
            rendering_path.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(cert_aliased.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&cert_aliased.stderr).contains("assurance-rendering.json"));

    let obs_aliased = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--observations",
            rendering_path.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(obs_aliased.status.code(), Some(4));
    assert!(String::from_utf8_lossy(&obs_aliased.stderr).contains("assurance-rendering.json"));
}

#[test]
fn claims_rendering_hashes_raw_bom_source_and_omits_claimbook_artifact_under_format_md() {
    let dir = fresh_dir("bom-and-md-artifact");
    let source = dir.join("bom.mm");
    let out_dir = dir.join("out");
    let mut raw_bytes = vec![0xEF, 0xBB, 0xBF];
    raw_bytes.extend_from_slice(SIMPLE_SOURCE.as_bytes());
    fs::write(&source, &raw_bytes).expect("write UTF-8 BOM source");
    let expected_sha = mumei_core::native_bundle::sha256(&raw_bytes);

    let out = run_mumei(
        &dir,
        &[
            "claims",
            "bom.mm",
            "--format",
            "md",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    let artifacts = rendering["artifacts"].as_array().expect("artifacts");
    let input_art = artifacts
        .iter()
        .find(|a| a["id"] == "input")
        .expect("input artifact");
    assert_eq!(input_art["sha256"], expected_sha);
    assert!(
        !artifacts.iter().any(|a| a["id"] == "claimbook"),
        "must not fabricate claimbook artifact under --format md: {artifacts:?}"
    );
}

#[test]
fn claims_rendering_omits_cert_provenance_for_uncertified_atom_and_preserves_cert_policy() {
    let dir = fresh_dir("partial-cert-and-policy");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write initial source");

    let verify_out = run_mumei(&dir, &["verify", "main.mm", "--proof-cert"]);
    assert_eq!(verify_out.status.code(), Some(0));

    // Append a new uncertified atom after certificate generation (leaving cert intact).
    let expanded = format!(
        "{SIMPLE_SOURCE}\natom brand_new(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x;\n  effects: [];\n  body: x;\n"
    );
    fs::write(&source, expanded).expect("write expanded source");

    let out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rendering = read_json(&out_dir.join("assurance-rendering.json"));
    let items = rendering["items"].as_array().expect("items");
    let certified_item = items
        .iter()
        .find(|i| {
            i["subject"] == "increment" && i["claim"] == "source_to_solver_or_kernel_obligation"
        })
        .expect("increment item");
    assert!(certified_item["provenance"]
        .as_array()
        .expect("prov")
        .iter()
        .any(|p| p["source"] == "proof_certificate"));

    let new_item = items
        .iter()
        .find(|i| {
            i["subject"] == "brand_new" && i["claim"] == "source_to_solver_or_kernel_obligation"
        })
        .expect("brand_new item");
    assert_eq!(new_item["state"], "unchecked");
    assert!(
        !new_item["provenance"]
            .as_array()
            .expect("prov")
            .iter()
            .any(|p| p["source"] == "proof_certificate"),
        "uncertified atom must not reference proof_certificate: {new_item}"
    );

    // Patch verifier_policy_version on the certificate to simulate an older policy;
    // rendering must report the certificate's policy version, not the current CLI's.
    let cert_path = dir.join("main.proof.json");
    let mut cert_json: Value = read_json(&cert_path);
    cert_json["verifier_policy_version"] = serde_json::json!(70);
    fs::write(
        &cert_path,
        serde_json::to_string_pretty(&cert_json).expect("serialize cert"),
    )
    .expect("write patched cert");

    let legacy_out_dir = dir.join("out-legacy");
    let legacy_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--out-dir",
            legacy_out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(legacy_out.status.code(), Some(0));
    let legacy_rendering = read_json(&legacy_out_dir.join("assurance-rendering.json"));
    assert_eq!(
        legacy_rendering["source"]["verifier_policy"]["version"],
        "70"
    );
}

#[test]
fn claims_rendering_trust_inventory_provenance_respects_format() {
    let dir = fresh_dir("trust-inventory-provenance");
    let source = dir.join("main.mm");
    fs::write(
        &source,
        r#"
trusted atom ext_call(x: i64) -> i64
  requires: x >= 0;
  ensures: result >= 0;
  effects: [];
  body: x;
"#,
    )
    .expect("write source");

    // Under --format json, trust-inventory.json is written and referenced with sha256.
    let json_dir = dir.join("out-json");
    let json_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--format",
            "json",
            "--trust-inventory",
            "--out-dir",
            json_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(
        json_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&json_out.stderr)
    );
    assert!(json_dir.join("trust-inventory.json").exists());
    let json_rendering = read_json(&json_dir.join("assurance-rendering.json"));
    let has_ti_artifact = json_rendering["artifacts"]
        .as_array()
        .expect("artifacts")
        .iter()
        .any(|a| {
            a["id"] == "trust-inventory"
                && a["path"] == "trust-inventory.json"
                && a["sha256"].as_str().is_some_and(|s| s.len() == 64)
        });
    assert!(
        has_ti_artifact,
        "expected trust-inventory artifact with sha256"
    );

    // Under --format md, trust-inventory.json is NOT written and must not be claimed as a path.
    let md_dir = dir.join("out-md");
    let md_out = run_mumei(
        &dir,
        &[
            "claims",
            "main.mm",
            "--format",
            "md",
            "--trust-inventory",
            "--out-dir",
            md_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ],
    );
    assert_eq!(
        md_out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&md_out.stderr)
    );
    assert!(!md_dir.join("trust-inventory.json").exists());
    let md_rendering = read_json(&md_dir.join("assurance-rendering.json"));
    let ti_items: Vec<&Value> = md_rendering["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter(|item| item["claim"] == "trust_boundary")
        .collect();
    assert!(!ti_items.is_empty());
    for item in ti_items {
        for prov in item["provenance"].as_array().expect("provenance") {
            if prov["source"] == "trust_inventory" {
                assert!(
                    prov.get("path").is_none(),
                    "must not claim trust-inventory.json path under --format md: {prov}"
                );
            }
        }
    }
}

#[test]
fn claims_rendering_never_leaks_secret_sentinel() {
    let dir = fresh_dir("secret-sentinel");
    let source = dir.join("main.mm");
    let out_dir = dir.join("out");
    fs::write(&source, SIMPLE_SOURCE).expect("write source");

    let sentinel = "MUMEI_FAKE_SECRET_SENTINEL_RENDERING_9999";
    let output = Command::new(mumei_bin())
        .current_dir(&dir)
        .env("OPENAI_API_KEY", sentinel)
        .env("MUMEI_REGISTRY_TOKEN", sentinel)
        .args([
            "claims",
            "main.mm",
            "--out-dir",
            out_dir.to_str().expect("utf-8"),
            "--assurance-rendering",
            "machine",
        ])
        .output()
        .expect("run mumei claims");
    assert_eq!(output.status.code(), Some(0));
    let rendering_text =
        fs::read_to_string(out_dir.join("assurance-rendering.json")).expect("read rendering");
    assert!(!rendering_text.contains(sentinel));
    assert!(!String::from_utf8_lossy(&output.stdout).contains(sentinel));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(sentinel));
}
