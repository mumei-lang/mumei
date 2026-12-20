use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use mumei_core::proof_cert::{compare_loaded_escalation_bundle, EscalationBundle};
use serde_json::Value;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("mumei_{name}_{}_{}", std::process::id(), nonce))
}

fn write_unknown_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let fixture = dir.join("foo.mm");
    std::fs::write(
        &fixture,
        r#"
atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { 0 };
"#,
    )
    .expect("write unknown fixture");
    fixture
}

#[test]
fn verify_emit_escalation_bundle_writes_unknown_candidates() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let dir = temp_dir("escalation_bundle_emit");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let fixture = write_unknown_fixture(&dir);
    let bundle_path = fixture.with_extension("escalation-bundle.json");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--emit")
        .arg("escalation-bundle")
        .arg(&fixture)
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify: {err}"));

    // The candidate stays `unknown`, so the run is inconclusive (exit 3), not
    // verified; the bundle must still be written.
    assert_eq!(
        output.status.code(),
        Some(3),
        "an undischarged unknown candidate is inconclusive\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        bundle_path.exists(),
        "expected default bundle path {}",
        bundle_path.display()
    );

    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&bundle_path).expect("read bundle json"))
            .expect("parse bundle json");
    let candidates = payload["candidates"].as_array().expect("candidates array");
    assert!(
        candidates.iter().any(|candidate| {
            candidate["z3_check_result"] == "unknown"
                && candidate["z3_result_class"] == "unknown"
                && candidate
                    .get("escalation_reason")
                    .and_then(Value::as_str)
                    .is_some_and(|reason| !reason.is_empty())
        }),
        "expected at least one unknown Lean escalation candidate: {payload:#}"
    );
    assert_eq!(
        candidates[0]["logic_fragment_tag"], "nonlinear_arithmetic",
        "candidate should expose the primary P8-C logic fragment"
    );
    assert_eq!(
        payload["summary"]["by_z3_result_class"]["unknown"], 1,
        "summary should include unknown result class"
    );

    std::fs::remove_dir_all(dir).expect("remove temp dir");
}

#[test]
fn regenerated_escalation_bundle_rejects_candidate_and_policy_drift() {
    let root = tempfile::tempdir().unwrap();
    let mut outputs = Vec::new();
    for name in ["loaded", "fresh"] {
        let dir = root.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        write_unknown_fixture(&dir);
        let output = Command::new(env!("CARGO_BIN_EXE_mumei"))
            .current_dir(&dir)
            .env("HOME", &dir)
            .env("USERPROFILE", &dir)
            .env("MUMEI_QUERY_CACHE", "off")
            .args([
                "verify",
                "--solver-timeout",
                "50",
                "--emit",
                "escalation-bundle",
                "foo.mm",
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(3), "{output:?}");
        outputs.push(dir.join("foo.escalation-bundle.json"));
    }
    let original: Value = serde_json::from_slice(&std::fs::read(&outputs[0]).unwrap()).unwrap();
    let fresh: EscalationBundle =
        serde_json::from_slice(&std::fs::read(&outputs[1]).unwrap()).unwrap();
    assert_eq!(fresh.candidates.len(), 1);
    compare_loaded_escalation_bundle(&outputs[0], &fresh).unwrap();
    let fixture = root.path().join("drift.json");
    let mut unsupported = original.clone();
    unsupported["candidates"][0]["unsupported_assumptions"] = serde_json::json!(["extra"]);
    std::fs::write(&fixture, serde_json::to_vec(&unsupported).unwrap()).unwrap();
    assert_eq!(
        compare_loaded_escalation_bundle(&fixture, &fresh),
        Err("invalid escalation bundle identity representation".into())
    );
    for (pointer, replacement) in [
        ("/bundle_schema_version", serde_json::json!(1)),
        ("/candidates/0/requires", serde_json::json!("false")),
        ("/candidates/0/body_expr", serde_json::json!("changed")),
        ("/candidates/0/dependencies", serde_json::json!(["other"])),
        (
            "/candidates/0/translator_version",
            serde_json::json!("changed"),
        ),
        (
            "/candidates/0/bridge_lemma_hash",
            serde_json::json!("changed"),
        ),
        ("/summary/candidate_count", serde_json::json!(0)),
        ("/candidates", serde_json::json!([])),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        std::fs::write(&fixture, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert_eq!(
            compare_loaded_escalation_bundle(&fixture, &fresh),
            Err("escalation bundle evidence identity mismatch".into()),
            "{pointer}"
        );
    }
}

#[test]
fn verify_escalate_lean_invokes_bridge_and_updates_proof_cert() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let dir = temp_dir("escalate_lean_bridge");
    let bridge_repo = dir.join("mumei-lean");
    let bridge_scripts = bridge_repo.join("scripts");
    std::fs::create_dir_all(&bridge_scripts).expect("create fake bridge dir");
    let fixture = write_unknown_fixture(&dir);
    let cert_path = dir.join("foo.proof.json");
    let bridge_script = bridge_scripts.join("bridge.py");
    std::fs::write(
        &bridge_script,
        r#"
import argparse
import json
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--escalation-bundle", required=True)
parser.add_argument("--lean-cert-out", required=True)
parser.add_argument("--out-dir")
args = parser.parse_args()

bundle_path = Path(args.escalation_bundle)
payload = json.loads(bundle_path.read_text())
(Path(__file__).resolve().parents[1] / "bridge_called.txt").write_text(str(bundle_path))
for candidate in payload.get("candidates", []):
    candidate["z3_check_result"] = "lean_verified"
    candidate["status"] = "verified"
    candidate["lean_metadata"] = {
        "status": "lean_verified",
        "theorem_name": f"{candidate['name']}_correct",
        "translator_version": candidate.get("translator_version", ""),
        "bridge_lemma_hash": candidate.get("bridge_lemma_hash", ""),
        "proof_path": "generated/Generated/Foo.lean",
        "diagnostics": [],
        "known_witness_used": False,
        "lean_solver_time_s": 7.5,
        "tactic_search": {
            "stage": "build_failure",
            "adopted_tactic": "mumei_ff_mod",
            "candidates_tried": ["omega", "mumei_ff_mod"],
            "search_time_s": 2.5,
            "exhausted": False,
            "timed_out": False,
            "supersedes_manual_lemma_reason": "unknown_obligation_requires_manual_lemma",
        },
    }
payload["lean_cert_schema_version"] = "1.0-lean"
Path(args.lean_cert_out).parent.mkdir(parents=True, exist_ok=True)
Path(args.lean_cert_out).write_text(json.dumps(payload))
"#,
    )
    .expect("write fake bridge");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--escalate-lean")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&fixture)
        .env("MUMEI_LEAN_PATH", &bridge_repo)
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify --escalate-lean: {err}"));

    assert!(
        output.status.success(),
        "--escalate-lean should accept fake bridge output\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(bridge_repo.join("bridge_called.txt").exists());

    let cert: Value =
        serde_json::from_str(&std::fs::read_to_string(&cert_path).expect("read proof cert"))
            .expect("parse proof cert");
    let atom = cert["atoms"].as_array().unwrap().first().unwrap();
    assert_eq!(atom["z3_check_result"], "lean_verified");
    assert_eq!(atom["status"], "verified");
    assert_eq!(atom["lean_metadata"]["status"], "lean_verified");
    assert_eq!(atom["lean_result_metadata"]["status"], "lean_verified");
    // Bridge provenance survives the round-trip through the escalation bundle.
    assert_eq!(atom["lean_result_metadata"]["known_witness_used"], false);
    assert_eq!(atom["lean_result_metadata"]["lean_solver_time_s"], 7.5);
    let search = &atom["lean_result_metadata"]["tactic_search"];
    assert_eq!(search["stage"], "build_failure");
    assert_eq!(search["adopted_tactic"], "mumei_ff_mod");
    assert_eq!(search["candidates_tried"][1], "mumei_ff_mod");
    assert_eq!(search["search_time_s"], 2.5);
    assert_eq!(search["timed_out"], false);
    assert_eq!(
        search["supersedes_manual_lemma_reason"],
        "unknown_obligation_requires_manual_lemma"
    );
    assert_eq!(cert["all_verified"], true);

    std::fs::remove_dir_all(dir).expect("remove temp dir");
}

#[test]
fn verify_escalate_lean_rejects_stale_bridge_metadata() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let dir = temp_dir("escalate_lean_stale_bridge");
    let bridge_repo = dir.join("mumei-lean");
    let bridge_scripts = bridge_repo.join("scripts");
    std::fs::create_dir_all(&bridge_scripts).expect("create fake bridge dir");
    let fixture = write_unknown_fixture(&dir);
    let cert_path = dir.join("foo.proof.json");
    let bridge_script = bridge_scripts.join("bridge.py");
    std::fs::write(
        &bridge_script,
        r#"
import argparse
import json
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--escalation-bundle", required=True)
parser.add_argument("--lean-cert-out", required=True)
parser.add_argument("--out-dir")
args = parser.parse_args()

payload = json.loads(Path(args.escalation_bundle).read_text())
for candidate in payload.get("candidates", []):
    candidate["z3_check_result"] = "lean_verified"
    candidate["status"] = "verified"
    candidate["translator_version"] = "stale-translator"
    candidate["lean_metadata"] = {
        "status": "lean_verified",
        "theorem_name": "",
        "translator_version": "stale-translator",
        "bridge_lemma_hash": candidate.get("bridge_lemma_hash", ""),
        "proof_path": "generated/Generated/Foo.lean",
        "diagnostics": [],
    }
Path(args.lean_cert_out).parent.mkdir(parents=True, exist_ok=True)
Path(args.lean_cert_out).write_text(json.dumps(payload))
"#,
    )
    .expect("write fake bridge");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--escalate-lean")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&fixture)
        .env("MUMEI_LEAN_PATH", &bridge_repo)
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify --escalate-lean: {err}"));

    // Rejected stale metadata leaves the candidate open: inconclusive (3),
    // neither verified (0) nor an internal error (5).
    assert_eq!(
        output.status.code(),
        Some(3),
        "stale Lean metadata should leave the run inconclusive, not crash it\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let cert: Value =
        serde_json::from_str(&std::fs::read_to_string(&cert_path).expect("read proof cert"))
            .expect("parse proof cert");
    let atom = cert["atoms"].as_array().unwrap().first().unwrap();
    assert_eq!(atom["z3_check_result"], "unknown");
    assert_eq!(cert["all_verified"], false);

    std::fs::remove_dir_all(dir).expect("remove temp dir");
}

fn write_bitvec_unknown_fixture(dir: &std::path::Path) -> std::path::PathBuf {
    let fixture = dir.join("bv.mm");
    std::fs::write(
        &fixture,
        r#"
atom bv_fermat3(x: i64, y: i64, z: i64) -> i64
semantics: bitvec;
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { (x ^ y) & z };
"#,
    )
    .expect("write bitvec unknown fixture");
    fixture
}

#[test]
fn verify_emit_escalation_bundle_marks_bitvec_candidates_bv64() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let dir = temp_dir("escalation_bundle_bv_encoding");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let fixture = write_bitvec_unknown_fixture(&dir);
    let bundle_path = fixture.with_extension("escalation-bundle.json");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--emit")
        .arg("escalation-bundle")
        .arg(&fixture)
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify: {err}"));

    assert!(
        bundle_path.exists(),
        "expected bundle at {}\nstdout:\n{}\nstderr:\n{}",
        bundle_path.display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&bundle_path).expect("read bundle json"))
            .expect("parse bundle json");
    let candidates = payload["candidates"].as_array().expect("candidates array");
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate["encoding"] == "bv64"),
        "every bitvec candidate must carry encoding bv64: {payload:#}"
    );
    assert!(
        !candidates.is_empty(),
        "expected at least one escalation candidate: {payload:#}"
    );
    assert_eq!(
        payload["summary"]["by_encoding"]["bv64"],
        serde_json::json!(candidates.len()),
        "summary must count bv64 candidates: {payload:#}"
    );

    // The escalation bundle is generated from the proof certificate, so the
    // per-candidate encoding being bv64 already proves the certificate atom
    // carried it upstream.
}

#[test]
fn verify_emit_escalation_bundle_marks_int_candidates_int() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let dir = temp_dir("escalation_bundle_int_encoding");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let fixture = write_unknown_fixture(&dir);
    let bundle_path = fixture.with_extension("escalation-bundle.json");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--emit")
        .arg("escalation-bundle")
        .arg(&fixture)
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify: {err}"));
    assert!(bundle_path.exists());

    let payload: Value =
        serde_json::from_str(&std::fs::read_to_string(&bundle_path).expect("read bundle json"))
            .expect("parse bundle json");
    let candidates = payload["candidates"].as_array().expect("candidates array");
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate["encoding"] == "int"),
        "int-mode candidates must carry encoding int: {payload:#}"
    );
    let _ = output;
}
