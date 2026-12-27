use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn unique_temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system time")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create fixture dir");
    dir
}

fn did_open_diagnostics(source_path: &Path, source: &str) -> Vec<Value> {
    let uri = format!("file://{}", source_path.display());
    let did_open = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": {
            "textDocument": {
                "uri": uri,
                "languageId": "mumei",
                "version": 1,
                "text": source
            }
        }
    });
    let body = serde_json::to_string(&did_open).expect("serialize didOpen");
    let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);

    let mut child = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("lsp")
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn mumei lsp");
    child
        .stdin
        .as_mut()
        .expect("open lsp stdin")
        .write_all(frame.as_bytes())
        .expect("write didOpen");
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("wait for lsp");

    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let mut diagnostics = Vec::new();
    for chunk in stdout.split("Content-Length: ").skip(1) {
        let Some((_, body)) = chunk.split_once("\r\n\r\n") else {
            continue;
        };
        let mut stream = serde_json::Deserializer::from_str(body).into_iter::<Value>();
        let Some(Ok(message)) = stream.next() else {
            continue;
        };
        if message.get("method").and_then(Value::as_str) != Some("textDocument/publishDiagnostics")
        {
            continue;
        }
        if let Some(items) = message
            .pointer("/params/diagnostics")
            .and_then(Value::as_array)
        {
            diagnostics.extend(items.clone());
        }
    }
    diagnostics
}

fn exchange_lsp(dir: &Path, requests: &[Value]) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("lsp")
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for request in requests {
        let body = request.to_string();
        write!(stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut stdout = BufReader::new(output.stdout.as_slice());
    let mut messages = Vec::new();
    let mut header = String::new();
    while stdout.read_line(&mut header).unwrap() != 0 {
        let length = header
            .trim()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse::<usize>()
            .unwrap();
        header.clear();
        stdout.read_line(&mut header).unwrap();
        assert_eq!(header, "\r\n");
        let mut body = vec![0; length];
        stdout.read_exact(&mut body).unwrap();
        messages.push(serde_json::from_slice(&body).unwrap());
        header.clear();
    }
    messages
}

#[test]
fn lsp_status_triage_and_validated_repair_follow_document_changes() {
    let dir = tempfile::tempdir().unwrap();
    let uri = format!("file://{}/status.mm", dir.path().display());
    let source = concat!(
        "atom bitwise(x: i64) -> i64\n  requires: true; ensures: result == x; body: x & x;\n",
        "atom div(a: i64, b: i64) -> i64\n  ensures: true;\n  body: a / b;\n",
    );
    let repaired = source.replace("  body: a / b;", "  requires: b != 0;\n  body: a / b;");
    let range = json!({
        "start": {"line": 0, "character": 0},
        "end": {"line": 4, "character": 14}
    });
    let request = |id, method, params| json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    let notify = |method, params| json!({"jsonrpc": "2.0", "method": method, "params": params});
    let doc = json!({"textDocument": {"uri": uri}});
    let hover =
        |line| json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": 5}});
    let action =
        json!({"textDocument": {"uri": uri}, "range": range, "context": {"diagnostics": []}});
    let outside_action = json!({
        "textDocument": {"uri": uri}, "context": {"diagnostics": []},
        "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 0}}
    });
    let messages = exchange_lsp(
        dir.path(),
        &[
            request(
                1,
                "initialize",
                json!({"capabilities": {"workspace": {"workspaceEdit": {"documentChanges": true}}}}),
            ),
            notify(
                "textDocument/didOpen",
                json!({"textDocument": {"uri": uri, "languageId": "mumei", "version": 1, "text": source}}),
            ),
            request(2, "textDocument/codeLens", doc.clone()),
            request(3, "textDocument/hover", hover(2)),
            request(4, "textDocument/codeAction", action.clone()),
            request(5, "textDocument/codeAction", outside_action),
            notify(
                "textDocument/didChange",
                json!({"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": repaired}]}),
            ),
            request(6, "textDocument/hover", hover(2)),
            request(7, "textDocument/codeAction", action.clone()),
            notify("textDocument/didClose", doc.clone()),
            request(8, "textDocument/codeLens", doc),
            request(9, "textDocument/codeAction", action),
        ],
    );
    let response = |id: i64| &messages.iter().find(|msg| msg["id"] == id).unwrap()["result"];
    let diagnostics: Vec<_> = messages
        .iter()
        .filter(|msg| msg["method"] == "textDocument/publishDiagnostics")
        .map(|msg| {
            assert_eq!(msg["params"]["uri"], uri);
            msg["params"]["diagnostics"].as_array().unwrap()
        })
        .collect();
    assert_eq!(diagnostics.len(), 3);
    assert_eq!(response(1)["capabilities"]["codeActionProvider"], true);
    let failure = diagnostics[0]
        .iter()
        .find(|diag| diag["source"] == "mumei-z3")
        .unwrap();
    assert_eq!(failure["severity"], 1);
    assert!(failure["range"]["start"]["line"].as_u64().unwrap() >= 2);
    let data = &failure["data"];
    assert_eq!(data["verification_status"]["status"], "refuted");
    assert_eq!(data["failure_triage"]["outcome_class"], "refuted");
    assert_eq!(
        data["failure_triage"]["category"],
        "missing_precondition_or_guard"
    );
    assert!(data["counterexample"].is_object());
    assert!(data["counterexample_provenance"].is_object());
    assert!(data["failure_triage"]["counterexample_inputs"].is_object());
    let lens = |atom: &str| {
        response(2)
            .as_array()
            .unwrap()
            .iter()
            .find(|lens| {
                lens["data"]["kind"] == "verificationStatus" && lens["data"]["atom"] == atom
            })
            .unwrap()
    };
    let scoped = lens("bitwise")["command"]["title"].as_str().unwrap();
    assert!(
        scoped.contains("verified [scope: i64=bv64/two's-complement"),
        "{scoped}"
    );
    let failed_lens = lens("div");
    assert_eq!(
        failed_lens["data"]["failure_triage"],
        data["failure_triage"]
    );
    assert_eq!(
        failed_lens["command"]["command"],
        "mumei.showFailureExplainer"
    );
    assert_eq!(
        failed_lens["command"]["arguments"][2]["verification_status"],
        data["verification_status"]
    );
    let hover = response(3)["contents"]["value"].as_str().unwrap();
    let diagnostic_message = failure["message"].as_str().unwrap();
    for text in [hover, diagnostic_message] {
        for part in [
            "Failure explainer",
            "counterexample inputs",
            "likely cause",
            "1.",
            "b != 0",
        ] {
            assert!(text.contains(part), "{part:?} missing in {text}");
        }
    }
    let fixes = response(4).as_array().unwrap();
    assert_eq!(fixes.len(), 1, "{fixes:?}");
    assert_eq!(fixes[0]["kind"], "quickfix");
    let changes = &fixes[0]["edit"]["documentChanges"][0];
    assert_eq!(changes["textDocument"], json!({"uri": uri, "version": 1}));
    let edit = &changes["edits"][0];
    assert_eq!(
        edit["range"],
        json!({
            "start": {"line": 4, "character": 2}, "end": {"line": 4, "character": 2}
        })
    );
    assert_eq!(edit["newText"], "requires: b != 0;\n  ");
    assert_eq!(response(5), &json!([]));
    assert!(diagnostics[1]
        .iter()
        .all(|diag| diag["source"] != "mumei-z3"));
    assert!(response(6)["contents"]["value"]
        .as_str()
        .unwrap()
        .contains("Z3 checks passed; Lean escalation candidate [scope: i64=int/unbounded"));
    assert_eq!(response(7), &json!([]));
    assert!(diagnostics[2].is_empty());
    assert_eq!(response(8), &json!([]));
    assert_eq!(response(9), &json!([]));
}

#[test]
fn lsp_weaker_postcondition_is_review_only_and_rejected_guard_is_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    let uri = format!("file://{}/review.mm", dir.path().display());
    let source =
        "atom f(x: i64)\n  requires: x < 0;\n  ensures \"negative\": result < 0;\n  body: x + 1;\n";
    let messages = exchange_lsp(
        dir.path(),
        &[
            json!({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
                "textDocument": {"uri": uri, "version": 1, "text": source}
            }}),
            json!({"jsonrpc": "2.0", "id": 1, "method": "textDocument/codeAction", "params": {
                "textDocument": {"uri": uri}, "context": {"diagnostics": []},
                "range": {"start": {"line": 0, "character": 5}, "end": {"line": 3, "character": 0}}
            }}),
        ],
    );
    let diagnostics = messages[0]["params"]["diagnostics"].as_array().unwrap();
    let failure = diagnostics
        .iter()
        .find(|diag| diag["source"] == "mumei-z3")
        .unwrap();
    let triage = &failure["data"]["failure_triage"];
    assert_eq!(triage["violated_clause"], "result < 0");
    assert_eq!(triage["violated_clause_label"], "negative");
    assert_eq!(triage["counterexample_inputs"]["x"], -1);
    assert!(triage["next_actions"].as_array().unwrap().len() > 1);
    assert!(failure["message"]
        .as_str()
        .unwrap()
        .contains("violated clause: negative"));
    let repairs = messages[1]["result"].as_array().unwrap();
    assert_eq!(repairs.len(), 1, "{repairs:?}");
    assert!(repairs[0]["title"]
        .as_str()
        .unwrap()
        .ends_with("[review-only, weakens contract]"));
    assert!(repairs[0]["disabled"].is_object());
    assert!(repairs[0].get("edit").is_none());
    assert_ne!(repairs[0]["isPreferred"], true);
}

#[test]
fn lsp_unsupported_quantified_calls_are_inconclusive_without_counterexample() {
    let dir = tempfile::tempdir().unwrap();
    let source = concat!(
        "atom ident(x: i64) requires: true; ensures: result == x; body: x;\n",
        "atom all_equal(arr: [i64], n: i64)\n",
        "  requires: n >= 2 && len(arr) >= n && forall(i, 0, n, ident(arr[i]) == arr[i]);\n",
        "  ensures: arr[0] == arr[1];\n",
        "  body: n;\n",
    );
    let diagnostics = did_open_diagnostics(&dir.path().join("unsupported.mm"), source);
    let warning = diagnostics
        .iter()
        .find(|diag| diag["source"] == "mumei-z3")
        .unwrap_or_else(|| panic!("expected an unsupported warning: {diagnostics:#?}"));
    assert_eq!(warning["severity"], 2);
    assert!(warning["message"]
        .as_str()
        .unwrap()
        .contains("inconclusive (unsupported)"));
    assert_eq!(
        warning["data"]["failure_triage"]["outcome_class"],
        "unsupported_fragment"
    );
    assert_eq!(
        warning["data"]["failure_triage"]["repair_candidates"],
        json!([])
    );
    assert!(warning["data"].get("counterexample").is_none());
}

/// Rewrite a certificate atom as discharged by mumei-lean: `lean_verified`
/// plus the Lean result metadata that `verify_certificate` requires before
/// it accepts the entry as proven.
fn mark_lean_verified(atom: &mut Value, theorem_name: &str) {
    atom["z3_check_result"] = Value::String("lean_verified".to_string());
    atom["z3_result_class"] = Value::String("unknown".to_string());
    atom["lean_result_metadata"] = serde_json::json!({
        "status": "lean_verified",
        "theorem_name": theorem_name,
        "translator_version": mumei_core::verification::LEAN_TRANSLATOR_VERSION,
        "bridge_lemma_hash": mumei_core::verification::LEAN_BRIDGE_LEMMA_HASH,
        "proof_path": format!("proofs/{theorem_name}.lean"),
        "diagnostics": [],
    });
}

const MULTI_ATOM_UNKNOWN_SOURCE: &str = concat!(
    "atom symbolic_pow_a(x: i64, y: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x**y && result == x;\n  body: x;\n\n",
    "atom symbolic_pow_b(x: i64, y: i64) -> i64\n  requires: x >= 1;\n  ensures: result == x**y && result == x;\n  body: x;\n",
);

fn escalated_atom_diagnostics(audit: &str, kernel_axioms: Option<Value>) -> Vec<Value> {
    let dir = unique_temp_dir("mumei-lsp-lean-escalated-audit");
    let source_path = dir.join("escalated.mm");
    let cert_path = dir.join("escalated.proof.json");
    std::fs::write(&source_path, MULTI_ATOM_UNKNOWN_SOURCE).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        cert_path.exists(),
        "certificate was not written (status {:?}):\n{}",
        generated.status.code(),
        String::from_utf8_lossy(&generated.stderr)
    );

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    let atom = cert["atoms"]
        .as_array_mut()
        .expect("atoms")
        .iter_mut()
        .find(|atom| atom["name"] == "symbolic_pow_b")
        .expect("symbolic_pow_b certificate entry");
    assert!(
        atom["escalation_reason"].as_str().is_some(),
        "expected an escalation reason: {atom:#}"
    );
    assert!(
        atom["z3_check_result"] == "unknown" || atom["z3_check_result"] == "skipped",
        "expected an unresolved escalation entry: {atom:#}"
    );
    mark_lean_verified(atom, "symbolic_pow_b_spec");
    atom["z3_check_result"] = Value::String("unknown".to_string());
    atom["status"] = Value::String("unverified".to_string());
    atom["lean_result_metadata"]["axiom_audit"] = Value::String(audit.to_string());
    if let Some(kernel_axioms) = kernel_axioms {
        atom["lean_result_metadata"]["kernel_axioms"] = kernel_axioms;
    }
    std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");

    let diagnostics = did_open_diagnostics(&source_path, MULTI_ATOM_UNKNOWN_SOURCE);
    let _ = std::fs::remove_dir_all(&dir);
    diagnostics
}

fn lean_escalation(diagnostic: &Value) -> Option<&Value> {
    diagnostic.pointer("/data/lean_escalation")
}

#[test]
fn lsp_reports_pending_lean_escalation_for_undecided_atoms() {
    let dir = unique_temp_dir("mumei-lsp-lean-pending");
    let source = "atom symbolic_pow(x: i64, y: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x**y && result == x;\n  body: x;\n";
    let source_path = dir.join("pending.mm");
    std::fs::write(&source_path, source).expect("write source");

    let diagnostics = did_open_diagnostics(&source_path, source);
    let _ = std::fs::remove_dir_all(&dir);

    let escalation = diagnostics
        .iter()
        .find_map(lean_escalation)
        .unwrap_or_else(|| panic!("expected a pending escalation diagnostic: {diagnostics:#?}"));
    assert_eq!(
        escalation.get("status").and_then(Value::as_str),
        Some("pending"),
        "{escalation}"
    );
    assert_eq!(
        escalation.get("atom").and_then(Value::as_str),
        Some("symbolic_pow"),
        "{escalation}"
    );
    assert!(
        escalation
            .get("escalation_reason")
            .and_then(Value::as_str)
            .is_some(),
        "expected an escalation reason: {escalation}"
    );
}

#[test]
fn lean_verified_method_does_not_match_a_top_level_atom_with_the_same_short_name() {
    let dir = unique_temp_dir("mumei-lsp-lean-qualified");
    let source = concat!(
        "struct Gauge { value: i64 }\n",
        "\n",
        "atom read(x: i64) -> i64\n",
        "  requires: x >= 0;\n",
        "  ensures: result >= 0;\n",
        "  body: x;\n",
        "\n",
        "impl Gauge {\n",
        "    atom read(self: Gauge) -> i64\n",
        "        requires: self.value >= 0;\n",
        "        ensures: result >= 0;\n",
        "        body: self.value;\n",
        "}\n",
    );
    let source_path = dir.join("qualified.mm");
    let cert_path = dir.join("qualified.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        generated.status.success(),
        "certificate generation failed:\n{}",
        String::from_utf8_lossy(&generated.stderr)
    );

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    let atoms = cert["atoms"].as_array_mut().expect("certificate atoms");
    let method = atoms
        .iter_mut()
        .find(|atom| atom.get("name").and_then(Value::as_str) == Some("Gauge::read"))
        .expect("qualified method entry in the certificate");
    mark_lean_verified(method, "Gauge_read_spec");
    std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");

    let diagnostics = did_open_diagnostics(&source_path, source);
    let _ = std::fs::remove_dir_all(&dir);

    let lean: Vec<&Value> = diagnostics
        .iter()
        .filter(|d| d.get("source").and_then(Value::as_str) == Some("mumei-lean"))
        .collect();
    assert_eq!(lean.len(), 1, "{diagnostics:#?}");
    // The method lives on line 8 (0-based); the same-named top-level atom is on line 2.
    assert_eq!(
        lean[0].pointer("/range/start/line").and_then(Value::as_u64),
        Some(8),
        "{:#?}",
        lean[0]
    );
}

#[test]
fn lsp_reports_lean_verified_atoms_from_a_sibling_certificate() {
    let dir = unique_temp_dir("mumei-lsp-lean-verified");
    let source =
        "atom clamp_low(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result >= 0;\n  body: x;\n";
    let source_path = dir.join("verified.mm");
    let cert_path = dir.join("verified.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        generated.status.success(),
        "certificate generation failed:\n{}",
        String::from_utf8_lossy(&generated.stderr)
    );

    // Rewrite the atom as discharged by mumei-lean, which is what the bridge
    // records when Z3 returned `unknown` and Lean closed the obligation.
    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    mark_lean_verified(&mut cert["atoms"][0], "clamp_low_spec");
    std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");

    let diagnostics = did_open_diagnostics(&source_path, source);
    let _ = std::fs::remove_dir_all(&dir);

    let diagnostic = diagnostics
        .iter()
        .find(|d| d.get("source").and_then(Value::as_str) == Some("mumei-lean"))
        .unwrap_or_else(|| panic!("expected a mumei-lean diagnostic: {diagnostics:#?}"));
    assert_eq!(diagnostic.get("severity").and_then(Value::as_u64), Some(3));
    let escalation = lean_escalation(diagnostic).expect("lean_escalation payload");
    assert_eq!(
        escalation.get("status").and_then(Value::as_str),
        Some("lean_verified"),
        "{escalation}"
    );
    assert_eq!(
        escalation.get("atom").and_then(Value::as_str),
        Some("clamp_low"),
        "{escalation}"
    );
}

/// `lean_verified` without acceptable Lean result metadata is what
/// `verify_certificate` calls `stale_translator`; the LSP must not surface it
/// as a completed proof.
#[test]
fn lean_verified_without_current_lean_metadata_is_reported_as_stale_not_verified() {
    let dir = unique_temp_dir("mumei-lsp-lean-stale");
    let source =
        "atom clamp_low(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result >= 0;\n  body: x;\n";
    let source_path = dir.join("stale.mm");
    let cert_path = dir.join("stale.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(generated.status.success());
    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let pristine: Value = serde_json::from_str(&raw).expect("parse certificate");

    // (label, certificate, surfaced_as_stale): entries whose atom-level
    // translator/bridge identifiers are current but whose Lean result record
    // is unacceptable surface as `stale_translator`; a mismatched identifier
    // inside the result record fails certificate loading outright, so no
    // certificate diagnostic is produced at all.
    let mut variants: Vec<(&str, Value, bool)> = Vec::new();

    let mut missing = pristine.clone();
    missing["atoms"][0]["z3_check_result"] = Value::String("lean_verified".to_string());
    missing["atoms"][0]["z3_result_class"] = Value::String("unknown".to_string());
    variants.push(("missing lean_result_metadata", missing, true));

    let mut wrong_status = pristine.clone();
    mark_lean_verified(&mut wrong_status["atoms"][0], "clamp_low_spec");
    wrong_status["atoms"][0]["lean_result_metadata"]["status"] =
        Value::String("lean_failed".to_string());
    variants.push(("non-verified Lean status", wrong_status, true));

    let mut empty_theorem = pristine.clone();
    mark_lean_verified(&mut empty_theorem["atoms"][0], "");
    variants.push(("empty theorem_name", empty_theorem, true));

    let mut stale_bridge = pristine.clone();
    mark_lean_verified(&mut stale_bridge["atoms"][0], "clamp_low_spec");
    stale_bridge["atoms"][0]["lean_result_metadata"]["bridge_lemma_hash"] =
        Value::String("0".repeat(64));
    variants.push(("stale metadata bridge_lemma_hash", stale_bridge, false));

    let mut stale_translator = pristine.clone();
    mark_lean_verified(&mut stale_translator["atoms"][0], "clamp_low_spec");
    stale_translator["atoms"][0]["lean_result_metadata"]["translator_version"] =
        Value::String("mumei-lean-translator-ir-v1".to_string());
    variants.push(("stale metadata translator_version", stale_translator, false));

    for (label, cert, surfaced_as_stale) in variants {
        std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");
        let diagnostics = did_open_diagnostics(&source_path, source);
        let lean: Vec<&Value> = diagnostics
            .iter()
            .filter(|d| d.get("source").and_then(Value::as_str) == Some("mumei-lean"))
            .collect();
        if surfaced_as_stale {
            assert_eq!(lean.len(), 1, "{label}: {diagnostics:#?}");
            assert_eq!(
                lean[0].get("severity").and_then(Value::as_u64),
                Some(2),
                "{label}: {:#?}",
                lean[0]
            );
            let escalation = lean_escalation(lean[0]).expect("lean_escalation payload");
            assert_eq!(
                escalation.get("status").and_then(Value::as_str),
                Some("stale_translator"),
                "{label}: {escalation}"
            );
        } else {
            assert!(lean.is_empty(), "{label}: {diagnostics:#?}");
        }
        assert!(
            !diagnostics.iter().any(|d| lean_escalation(d)
                .and_then(|e| e.get("status"))
                .and_then(Value::as_str)
                == Some("lean_verified")),
            "{label}: stale entry surfaced as lean_verified: {diagnostics:#?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_reports_rejected_lean_kernel_axiom_audit() {
    let dir = unique_temp_dir("mumei-lsp-lean-axiom-rejected");
    let source =
        "atom clamp_low(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result >= 0;\n  body: x;\n";
    let source_path = dir.join("rejected.mm");
    let cert_path = dir.join("rejected.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(generated.status.success());

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    mark_lean_verified(&mut cert["atoms"][0], "clamp_low_spec");
    cert["atoms"][0]["lean_result_metadata"]["kernel_axioms"] = serde_json::json!(["sorryAx"]);
    cert["atoms"][0]["lean_result_metadata"]["axiom_audit"] = Value::String("passed".to_string());
    std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");

    let diagnostics = did_open_diagnostics(&source_path, source);
    let lean: Vec<&Value> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.get("source").and_then(Value::as_str) == Some("mumei-lean"))
        .collect();
    assert_eq!(lean.len(), 1, "{diagnostics:#?}");
    let escalation = lean_escalation(lean[0]).expect("lean_escalation payload");
    assert_eq!(
        escalation.get("status").and_then(Value::as_str),
        Some("axiom_rejected"),
        "{escalation}"
    );
    assert!(
        lean[0]
            .get("message")
            .and_then(Value::as_str)
            .is_some_and(|message| message.contains("sorryAx")),
        "{lean:#?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_reports_rejected_audit_for_escalated_unknown_atom() {
    let diagnostics = escalated_atom_diagnostics("passed", Some(serde_json::json!(["sorryAx"])));
    let escalation = diagnostics
        .iter()
        .filter_map(lean_escalation)
        .find(|escalation| {
            escalation.get("atom").and_then(Value::as_str) == Some("symbolic_pow_b")
                && escalation.get("status").and_then(Value::as_str) == Some("axiom_rejected")
        })
        .unwrap_or_else(|| panic!("expected axiom_rejected diagnostic: {diagnostics:#?}"));
    assert_eq!(escalation["disallowed"], serde_json::json!(["sorryAx"]));
    assert!(
        !diagnostics
            .iter()
            .filter_map(lean_escalation)
            .any(|escalation| {
                escalation.get("atom").and_then(Value::as_str) == Some("symbolic_pow_b")
                    && escalation.get("status").and_then(Value::as_str) == Some("pending")
            }),
        "rejected audit must not also be reported as pending: {diagnostics:#?}"
    );
}

#[test]
fn lsp_reports_audit_error_for_escalated_unknown_atom() {
    let diagnostics = escalated_atom_diagnostics("error", None);
    let escalation = diagnostics
        .iter()
        .filter_map(lean_escalation)
        .find(|escalation| {
            escalation.get("atom").and_then(Value::as_str) == Some("symbolic_pow_b")
                && escalation.get("status").and_then(Value::as_str) == Some("axiom_rejected")
        })
        .unwrap_or_else(|| panic!("expected axiom_rejected diagnostic: {diagnostics:#?}"));
    assert!(escalation.get("disallowed").is_none(), "{escalation}");
    assert!(
        !diagnostics
            .iter()
            .filter_map(lean_escalation)
            .any(|escalation| {
                escalation.get("atom").and_then(Value::as_str) == Some("symbolic_pow_b")
                    && escalation.get("status").and_then(Value::as_str) == Some("pending")
            }),
        "rejected audit must not also be reported as pending: {diagnostics:#?}"
    );
}

#[test]
fn lsp_suppresses_stale_rejected_audit_for_live_settled_atom() {
    let dir = unique_temp_dir("mumei-lsp-lean-audit-settled");
    let source = concat!(
        "atom linear(x: i64) -> i64\n",
        "  requires: x >= 0;\n",
        "  ensures: result == x + 1;\n",
        "  body: x + 1;\n",
    );
    let source_path = dir.join("settled.mm");
    let cert_path = dir.join("settled.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        cert_path.exists(),
        "certificate was not written (status {:?}):\n{}",
        generated.status.code(),
        String::from_utf8_lossy(&generated.stderr)
    );

    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let mut cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    let atom = cert["atoms"]
        .as_array_mut()
        .expect("atoms")
        .iter_mut()
        .find(|atom| atom["name"] == "linear")
        .expect("linear certificate entry");
    mark_lean_verified(atom, "linear_spec");
    atom["z3_check_result"] = Value::String("unknown".to_string());
    atom["status"] = Value::String("unverified".to_string());
    atom["escalation_reason"] = Value::String("nonlinear_arithmetic".to_string());
    atom["lean_result_metadata"]["kernel_axioms"] = serde_json::json!(["sorryAx"]);
    atom["lean_result_metadata"]["axiom_audit"] = Value::String("passed".to_string());
    std::fs::write(&cert_path, cert.to_string()).expect("write patched certificate");

    let diagnostics = did_open_diagnostics(&source_path, source);
    let _ = std::fs::remove_dir_all(&dir);

    for status in ["axiom_rejected", "pending"] {
        assert!(
            !diagnostics
                .iter()
                .filter_map(lean_escalation)
                .any(|escalation| {
                    escalation.get("atom").and_then(Value::as_str) == Some("linear")
                        && escalation.get("status").and_then(Value::as_str) == Some(status)
                }),
            "live-settled atom must not be reported as {status}: {diagnostics:#?}"
        );
    }
}

#[test]
fn lsp_reports_every_pending_escalation_recorded_in_the_sibling_certificate() {
    let dir = unique_temp_dir("mumei-lsp-lean-pending-all");
    // Two undecided atoms: in-process verification stops at the first one, so
    // the second pending escalation can only come from the certificate.
    let source = MULTI_ATOM_UNKNOWN_SOURCE;
    let source_path = dir.join("pending_all.mm");
    let cert_path = dir.join("pending_all.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        cert_path.exists(),
        "certificate was not written (status {:?}):\n{}",
        generated.status.code(),
        String::from_utf8_lossy(&generated.stderr)
    );
    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    let candidates: Vec<&str> = cert["atoms"]
        .as_array()
        .expect("atoms")
        .iter()
        .filter(|a| a.get("escalation_reason").and_then(Value::as_str).is_some())
        .filter_map(|a| a["name"].as_str())
        .collect();
    assert_eq!(
        candidates,
        vec!["symbolic_pow_a", "symbolic_pow_b"],
        "fixture must record an escalation reason for both atoms: {cert:#}"
    );

    let diagnostics = did_open_diagnostics(&source_path, source);

    let mut pending: Vec<&str> = diagnostics
        .iter()
        .filter_map(lean_escalation)
        .filter(|e| e.get("status").and_then(Value::as_str) == Some("pending"))
        .filter_map(|e| e.get("atom").and_then(Value::as_str))
        .collect();
    pending.sort_unstable();
    assert_eq!(
        pending,
        vec!["symbolic_pow_a", "symbolic_pow_b"],
        "every pending atom must be reported exactly once: {diagnostics:#?}"
    );
    // Neither atom was refuted (the certificate records them `skipped`), so
    // every pending diagnostic is a warning.
    for diagnostic in diagnostics.iter().filter(|d| lean_escalation(d).is_some()) {
        assert_eq!(
            diagnostic.get("severity").and_then(Value::as_u64),
            Some(2),
            "{diagnostic:#}"
        );
    }

    // Editing the second atom into a trivially verified contract without
    // regenerating the certificate must drop its (now stale) pending entry.
    let edited = source.replace(
        "requires: x >= 1;\n  ensures: result == x**y && result == x;",
        "requires: x >= 1;\n  ensures: result == x;",
    );
    assert_ne!(edited, source);
    let diagnostics = did_open_diagnostics(&source_path, &edited);
    let _ = std::fs::remove_dir_all(&dir);

    let pending: Vec<&str> = diagnostics
        .iter()
        .filter_map(lean_escalation)
        .filter(|e| e.get("status").and_then(Value::as_str) == Some("pending"))
        .filter_map(|e| e.get("atom").and_then(Value::as_str))
        .collect();
    assert_eq!(
        pending,
        vec!["symbolic_pow_a"],
        "a certificate entry whose content_hash no longer matches must not be reported: {diagnostics:#?}"
    );
}

#[test]
fn live_z3_proof_does_not_hide_a_pending_escalation_that_still_requires_lean() {
    let dir = unique_temp_dir("mumei-lsp-lean-pending-after-unsat");
    // `square` is proven by Z3 but lies outside the decidable fragment (its
    // only bound is one-sided, so it is not an nlsat-first candidate), so the
    // escalation policy still routes it to mumei-lean; `linear` does not.
    let source = concat!(
        "atom square(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x * x;\n  body: x * x;\n\n",
        "atom linear(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x + 1;\n  body: x + 1;\n",
    );
    let source_path = dir.join("pending_after_unsat.mm");
    let cert_path = dir.join("pending_after_unsat.proof.json");
    std::fs::write(&source_path, source).expect("write source");

    let generated = Command::new(env!("CARGO_BIN_EXE_mumei"))
        .arg("verify")
        .arg("--proof-cert")
        .arg("--output")
        .arg(&cert_path)
        .arg(&source_path)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run mumei verify --proof-cert");
    assert!(
        cert_path.exists(),
        "certificate was not written (status {:?}):\n{}",
        generated.status.code(),
        String::from_utf8_lossy(&generated.stderr)
    );
    let raw = std::fs::read_to_string(&cert_path).expect("read certificate");
    let cert: Value = serde_json::from_str(&raw).expect("parse certificate");
    let square = cert["atoms"]
        .as_array()
        .expect("atoms")
        .iter()
        .find(|a| a["name"].as_str() == Some("square"))
        .expect("square entry");
    assert_eq!(
        square["z3_check_result"].as_str(),
        Some("unsat"),
        "fixture must be proven by Z3: {cert:#}"
    );
    assert!(
        square
            .get("escalation_reason")
            .and_then(Value::as_str)
            .is_some(),
        "fixture must still carry an escalation reason: {cert:#}"
    );

    let diagnostics = did_open_diagnostics(&source_path, source);
    let _ = std::fs::remove_dir_all(&dir);

    let pending: Vec<&str> = diagnostics
        .iter()
        .filter_map(lean_escalation)
        .filter(|e| e.get("status").and_then(Value::as_str) == Some("pending"))
        .filter_map(|e| e.get("atom").and_then(Value::as_str))
        .collect();
    assert_eq!(
        pending,
        vec!["square"],
        "a live Z3 proof must not suppress an escalation the policy still requires: {diagnostics:#?}"
    );
}

fn z3_diagnostics(diagnostics: &[Value]) -> Vec<&Value> {
    diagnostics
        .iter()
        .filter(|d| d.get("source").and_then(Value::as_str) == Some("mumei-z3"))
        .collect()
}

#[test]
fn inconclusive_z3_failure_is_a_warning_and_a_counterexample_is_an_error() {
    let dir = unique_temp_dir("mumei-lsp-z3-severity");
    let unknown_source = "atom symbolic_pow(x: i64, y: i64) -> i64\n  requires: x >= 0;\n  ensures: result == x**y && result == x;\n  body: x;\n";
    let unknown_path = dir.join("unknown.mm");
    std::fs::write(&unknown_path, unknown_source).expect("write source");
    let unknown = did_open_diagnostics(&unknown_path, unknown_source);

    let rejected_source =
        "atom too_small(x: i64) -> i64\n  requires: x >= 0;\n  ensures: result > x;\n  body: x;\n";
    let rejected_path = dir.join("rejected.mm");
    std::fs::write(&rejected_path, rejected_source).expect("write source");
    let rejected = did_open_diagnostics(&rejected_path, rejected_source);
    let _ = std::fs::remove_dir_all(&dir);

    let unknown = z3_diagnostics(&unknown);
    assert_eq!(unknown.len(), 1, "{unknown:#?}");
    assert_eq!(
        unknown[0].get("severity").and_then(Value::as_u64),
        Some(2),
        "{:#}",
        unknown[0]
    );
    assert_eq!(
        unknown[0]["data"]["verification_status"]["inconclusive"],
        true
    );
    assert!(unknown[0]["message"]
        .as_str()
        .unwrap()
        .contains("inconclusive"));
    assert!(unknown[0]["data"].get("counterexample").is_none());
    assert!(unknown[0]["data"]
        .get("counterexample_provenance")
        .is_none());
    assert!(unknown[0]["data"].get("lean_escalation").is_some());

    let rejected = z3_diagnostics(&rejected);
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(
        rejected[0].get("severity").and_then(Value::as_u64),
        Some(1),
        "{:#}",
        rejected[0]
    );
}
