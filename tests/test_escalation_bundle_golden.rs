//! Behavioral pin for the Wave 5 step-2 refactor: the escalation-bundle
//! output shape must stay bit-identical (modulo volatile `file`/`timestamp`
//! fields) while the lane is generalized behind a backend registry. If this
//! test fails after the refactor, the refactor changed observable behavior.
//!
//! Schema evolution note: the golden was regenerated exactly once, for the
//! W3 schema-versioning workstream, and the regeneration diff was verified
//! to be exactly the two additive fields (`bundle_schema_version: 2` on the
//! bundle, `obligation_kind: "postcondition"` on each candidate) with zero
//! removals and zero changed values. Any further regeneration needs the
//! same scrutiny.

use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    std::env::temp_dir().join(format!("mumei_{name}_{}_{}", std::process::id(), nonce))
}

fn normalize(bundle: &mut Value) {
    let obj = bundle.as_object_mut().expect("bundle object");
    obj.remove("timestamp");
    obj.remove("file");
}

#[test]
fn escalation_bundle_matches_golden_shape() {
    let bin = env!("CARGO_BIN_EXE_mumei");
    let manifest_dir = env!("CARGO_MANIFEST_DIR");
    let dir = temp_dir("escalation_bundle_golden");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let fixture = dir.join("golden.mm");
    std::fs::write(
        &fixture,
        std::fs::read_to_string(
            std::path::Path::new(manifest_dir).join("tests/fixtures/escalation_bundle_golden.mm"),
        )
        .expect("read golden fixture source"),
    )
    .expect("write fixture copy");
    let bundle_path = fixture.with_extension("escalation-bundle.json");

    let output = Command::new(bin)
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--emit")
        .arg("escalation-bundle")
        // Relative path: provenance_span.file echoes the invocation path,
        // so an absolute path would make the golden machine-dependent.
        .arg("golden.mm")
        .current_dir(&dir)
        .output()
        .unwrap_or_else(|err| panic!("failed to run mumei verify: {err}"));

    // fermat3 stays unknown, so the run is inconclusive; the bundle is the oracle.
    assert_eq!(
        output.status.code(),
        Some(3),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let mut actual: Value =
        serde_json::from_str(&std::fs::read_to_string(&bundle_path).expect("read bundle"))
            .expect("parse bundle");
    normalize(&mut actual);
    let mut expected: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(manifest_dir).join("tests/fixtures/escalation_bundle_golden.json"),
        )
        .expect("read golden json"),
    )
    .expect("parse golden json");
    normalize(&mut expected);

    assert_eq!(
        serde_json::to_string_pretty(&actual).expect("serialize actual"),
        serde_json::to_string_pretty(&expected).expect("serialize expected"),
        "escalation bundle shape drifted from the committed golden"
    );

    std::fs::remove_dir_all(&dir).ok();
}

// ---------------------------------------------------------------------------
// Apply-flow pins: a stub bridge that promotes candidates to `lean_verified`
// exercises the host-side evidence-application path end to end. The exact
// acceptance behavior is pinned here so the Wave 5 step-2 refactor cannot
// silently change what evidence is accepted or how verdicts flip.
// ---------------------------------------------------------------------------

const PROMOTING_BRIDGE: &str = r#"
import argparse, json, sys
from pathlib import Path
p = argparse.ArgumentParser()
p.add_argument("--escalation-bundle", required=True)
p.add_argument("--lean-cert-out", required=True)
p.add_argument("--out-dir")
a = p.parse_args()
payload = json.loads(Path(a.escalation_bundle).read_text())
TV = "mumei-lean-translator-ir-v2"
LH = "5716cfdd945d68b4a0d75d75c5ade1934cbd76e0dfe16734a8f3dd723cfdd8e9"
for cand in payload.get("candidates", []):
    cand["z3_check_result"] = "lean_verified"
    meta = {
        "status": "lean_verified",
        "theorem_name": cand["name"] + "_theorem",
        "translator_version": "TRANSLATOR_VERSION_TOKEN",
        "bridge_lemma_hash": LH,
        "kernel_axioms": [],
        "axiom_audit": "passed",
    }
    cand["lean_result_metadata"] = meta
payload["lean_cert_schema_version"] = "1.0-lean"
Path(a.lean_cert_out).write_text(json.dumps(payload))
"#;

const FERMAT_SRC: &str = r#"
atom fermat3(x: i64, y: i64, z: i64) -> i64
requires: x > 0 && y > 0 && z > 0;
ensures: x * x * x + y * y * y != z * z * z;
body: { 0 };
"#;

const CURRENT_TRANSLATOR_VERSION: &str = "mumei-lean-translator-ir-v2";

fn write_promoting_bridge(dir: &std::path::Path, translator_version: &str) -> std::path::PathBuf {
    let bridge_repo = dir.join("mumei-lean");
    let scripts = bridge_repo.join("scripts");
    std::fs::create_dir_all(&scripts).expect("create stub bridge dir");
    std::fs::write(
        scripts.join("bridge.py"),
        PROMOTING_BRIDGE.replace("TRANSLATOR_VERSION_TOKEN", translator_version),
    )
    .expect("write stub bridge");
    bridge_repo
}

fn run_escalate(
    dir: &std::path::Path,
    bridge_repo: &std::path::Path,
    extra: &[&str],
) -> std::process::Output {
    std::fs::write(dir.join("fermat.mm"), FERMAT_SRC).expect("write fermat fixture");
    Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--solver-timeout")
        .arg("50")
        .arg("--escalate-lean")
        .arg("--proof-cert")
        .arg("--output")
        .arg("cert.proof.json")
        .arg("fermat.mm")
        .args(extra)
        .env("MUMEI_LEAN_PATH", bridge_repo)
        .current_dir(dir)
        .output()
        .expect("run mumei verify --escalate-lean")
}

#[test]
fn apply_flow_current_evidence_flips_atom_to_lean_verified() {
    let dir = temp_dir("apply_flow_current");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let bridge_repo = write_promoting_bridge(&dir, CURRENT_TRANSLATOR_VERSION);
    let output = run_escalate(&dir, &bridge_repo, &[]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let cert: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cert.proof.json")).expect("read cert"),
    )
    .expect("parse cert");
    let atom = cert["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|a| a["name"] == "fermat3")
        .expect("fermat3 atom");
    assert_eq!(atom["status"], "verified");
    assert_eq!(atom["z3_check_result"], "lean_verified");
    let meta = atom
        .get("lean_result_metadata")
        .cloned()
        .or_else(|| atom.get("lean_metadata").cloned())
        .expect("lean metadata present");
    assert_eq!(meta["status"], "lean_verified");
    assert_eq!(meta["theorem_name"], "fermat3_theorem");
    assert_eq!(meta["translator_version"], "mumei-lean-translator-ir-v2");
    assert_eq!(
        meta["bridge_lemma_hash"],
        "5716cfdd945d68b4a0d75d75c5ade1934cbd76e0dfe16734a8f3dd723cfdd8e9"
    );
    // W2 dual-write pin: the same evidence must also appear under the
    // generic per-backend key so consumers can iterate escalation evidence
    // without knowing backend names.
    let generic = atom["escalation_evidence"]["lean"].clone();
    assert_eq!(
        generic["status"], "lean_verified",
        "dual-written generic evidence must mirror the legacy metadata"
    );
    assert_eq!(generic["theorem_name"], "fermat3_theorem");
    std::fs::remove_dir_all(&dir).ok();
}

// NOTE: the stale-evidence rejection path is the second half of the apply
// oracle: evidence naming a non-current translator must not flip the verdict.
// The stub bridge keys staleness off an argv marker; because the host never
// passes extra argv to the bridge, we instead pin the negative path by making
// the bridge always emit a stale translator version in a second fixture.
#[test]
fn apply_flow_stale_translator_evidence_does_not_flip_verdict() {
    let dir = temp_dir("apply_flow_stale");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let bridge_repo = write_promoting_bridge(&dir, "stale-translator-v0");
    let output = run_escalate(&dir, &bridge_repo, &[]);
    // Stale evidence must not promote: the atom stays an open escalation
    // candidate and the run is inconclusive (exit 3), not verified.
    assert_eq!(
        output.status.code(),
        Some(3),
        "stale evidence must leave the run inconclusive\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let cert: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("cert.proof.json")).expect("read cert"),
    )
    .expect("parse cert");
    let atom = cert["atoms"]
        .as_array()
        .expect("atoms array")
        .iter()
        .find(|a| a["name"] == "fermat3")
        .expect("fermat3 atom");
    assert_ne!(
        atom["z3_check_result"], "lean_verified",
        "stale evidence must not be applied"
    );
    assert_eq!(atom["status"], "escalation_candidate");
    // Evidence is recorded as provenance even when freshness gates reject
    // it: dual-write is unconditional, application is gated.
    assert_eq!(
        atom["escalation_evidence"]["lean"]["status"], "lean_verified",
        "rejected evidence must still be recorded under the generic key"
    );
    std::fs::remove_dir_all(&dir).ok();
}
