//! # LSP モジュール
//!
//! `mumei lsp` コマンドの実装。
//! JSON-RPC over stdio で Language Server Protocol を提供する。
//!
//! ## 対応機能
//! - `initialize` / `initialized` ハンドシェイク
//! - `textDocument/didOpen` / `textDocument/didChange` → パースして diagnostics 送信
//! - `textDocument/hover` — atom の requires/ensures 表示
//! - `textDocument/completion` — キーワード・atom・effect・type 名補完
//! - `textDocument/definition` — 定義ジャンプ
//! - `textDocument/codeLens` — intent drift と spec-code mapping のインライン表示
//! - `textDocument/codeAction` — 検証済みの修正候補
//! - `textDocument/publishDiagnostics` — Z3 検証エラーのリアルタイム表示
//! - `shutdown` / `exit`
use crate::agent;
use crate::commands::verify_human;
use crate::feedback::{
    infer_failure_type_from_error, report_matches_error, structured_feedback_for_error,
};
use mumei_core::parser;
use mumei_core::parser::{lexer::Lexer, token::Token};
use mumei_core::proof_cert;
use mumei_core::structured_feedback::{
    OutcomeClass, RepairCandidateKind, RepairValidationStatus, StructuredFeedback,
};
use mumei_core::verification;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
// =============================================================================
// メイン処理
// =============================================================================
/// `mumei lsp` のエントリポイント — stdio で JSON-RPC メッセージを処理
pub fn run() {
    eprintln!("mumei-lsp: starting (stdio mode)...");
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = stdout.lock();
    // ファイル URI → ソースコード のキャッシュ
    let mut documents: HashMap<String, String> = HashMap::new();
    // ファイル URI → パース済みアイテム のキャッシュ（completion/definition 用）
    let mut parsed_items: HashMap<String, Vec<parser::Item>> = HashMap::new();
    let mut verification_cache = HashMap::<String, DocumentVerification>::new();
    let mut versioned_workspace_edits = false;
    loop {
        // LSP メッセージを読み取り
        let message = match read_message(&mut reader) {
            Ok(msg) => msg,
            Err(e) => {
                eprintln!("mumei-lsp: read error: {}", e);
                break;
            }
        };
        // JSON パース
        let json: serde_json::Value = match serde_json::from_str(&message) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("mumei-lsp: JSON parse error: {}", e);
                continue;
            }
        };
        let method = json.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let id = json.get("id").cloned();
        match method {
            "initialize" => {
                versioned_workspace_edits = json
                    .pointer("/params/capabilities/workspace/workspaceEdit/documentChanges")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let result = serde_json::json!({
                    "capabilities": {
                        "textDocumentSync": 1,
                        "hoverProvider": true,
                        "completionProvider": {
                            "triggerCharacters": [".", ":"]
                        },
                        "definitionProvider": true,
                        "codeActionProvider": true,
                        "codeLensProvider": {
                            "resolveProvider": true
                        }
                    },
                    "serverInfo": {
                        "name": "mumei-lsp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                });
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "initialized" => {
                eprintln!("mumei-lsp: initialized");
            }
            "textDocument/didOpen" => {
                if let Some(params) = json.get("params") {
                    if let Some(td) = params.get("textDocument") {
                        let uri = td.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                        let text = td.get("text").and_then(|t| t.as_str()).unwrap_or("");
                        documents.insert(uri.to_string(), text.to_string());
                        let items = parser::parse_module(text);
                        parsed_items.insert(uri.to_string(), items);
                        let mut live = DocumentVerification::new(td);
                        let diagnostics = diagnose(uri, text, &mut live);
                        verification_cache.insert(uri.to_string(), live);
                        send_diagnostics(&mut writer, uri, &diagnostics);
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(params) = json.get("params") {
                    if let Some(td) = params.get("textDocument") {
                        let uri = td.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                        // contentChanges[0].text (full sync mode)
                        if let Some(changes) =
                            params.get("contentChanges").and_then(|c| c.as_array())
                        {
                            if let Some(change) = changes.first() {
                                if let Some(text) = change.get("text").and_then(|t| t.as_str()) {
                                    documents.insert(uri.to_string(), text.to_string());
                                    let items = parser::parse_module(text);
                                    parsed_items.insert(uri.to_string(), items);
                                    let mut live = DocumentVerification::new(td);
                                    let diagnostics = diagnose(uri, text, &mut live);
                                    verification_cache.insert(uri.to_string(), live);
                                    send_diagnostics(&mut writer, uri, &diagnostics);
                                }
                            }
                        }
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(params) = json.get("params") {
                    if let Some(td) = params.get("textDocument") {
                        let uri = td.get("uri").and_then(|u| u.as_str()).unwrap_or("");
                        documents.remove(uri);
                        parsed_items.remove(uri);
                        verification_cache.remove(uri);
                        // diagnostics をクリア
                        send_diagnostics(&mut writer, uri, &[]);
                    }
                }
            }
            "textDocument/hover" => {
                // 簡易 hover: カーソル行付近の `atom <name>(...)` を探索し、契約を表示
                let hover_result = if let Some(params) = json.get("params") {
                    let uri = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                        .unwrap_or("");
                    let line = params
                        .get("position")
                        .and_then(|p| p.get("line"))
                        .and_then(|l| l.as_u64())
                        .unwrap_or(0) as usize;
                    let character = params
                        .pointer("/position/character")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    if let Some(text) = documents.get(uri) {
                        build_hover(text, line, character, verification_cache.get(uri))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let result = if let Some(contents) = hover_result {
                    serde_json::json!({
                        "contents": {
                            "kind": "markdown",
                            "value": contents
                        }
                    })
                } else {
                    serde_json::Value::Null
                };

                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "textDocument/completion" => {
                let result = if let Some(params) = json.get("params") {
                    let uri = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                        .unwrap_or("");
                    build_completion_list(&parsed_items, uri)
                } else {
                    serde_json::json!([])
                };
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "textDocument/definition" => {
                let result = if let Some(params) = json.get("params") {
                    let uri = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                        .unwrap_or("");
                    let line = params
                        .get("position")
                        .and_then(|p| p.get("line"))
                        .and_then(|l| l.as_u64())
                        .unwrap_or(0) as usize;
                    let character = params
                        .get("position")
                        .and_then(|p| p.get("character"))
                        .and_then(|c| c.as_u64())
                        .unwrap_or(0) as usize;
                    if let Some(text) = documents.get(uri) {
                        let word = extract_word_at(text, line, character);
                        if word.is_empty() {
                            serde_json::Value::Null
                        } else {
                            find_definition(&parsed_items, &word)
                        }
                    } else {
                        serde_json::Value::Null
                    }
                } else {
                    serde_json::Value::Null
                };
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "textDocument/codeLens" => {
                let result = if let Some(params) = json.get("params") {
                    let uri = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                        .unwrap_or("");
                    if let Some(text) = documents.get(uri) {
                        build_code_lenses(text, uri, verification_cache.get(uri))
                    } else {
                        serde_json::json!([])
                    }
                } else {
                    serde_json::json!([])
                };
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "codeLens/resolve" => {
                let result = json
                    .get("params")
                    .cloned()
                    .unwrap_or_else(|| serde_json::json!({}));
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "textDocument/codeAction" => {
                let params = &json["params"];
                let uri = params["textDocument"]["uri"].as_str().unwrap_or("");
                let result = match (documents.get(uri), verification_cache.get(uri)) {
                    (Some(source), Some(cache)) => {
                        build_code_actions(source, uri, cache, params, versioned_workspace_edits)
                    }
                    _ => json!([]),
                };
                if let Some(id) = id {
                    send_response(&mut writer, id, result);
                }
            }
            "shutdown" => {
                eprintln!("mumei-lsp: shutdown requested");
                if let Some(id) = id {
                    send_response(&mut writer, id, serde_json::Value::Null);
                }
            }
            "exit" => {
                eprintln!("mumei-lsp: exit");
                break;
            }
            _ => {
                // 未対応メソッド — リクエストなら MethodNotFound を返す
                if let Some(id) = id {
                    send_error(
                        &mut writer,
                        id,
                        -32601,
                        &format!("Method not found: {}", method),
                    );
                }
            }
        }
    }
}
// =============================================================================
// 診断（パースエラー検出）
// =============================================================================
/// One `mumei` error per checked-parse failure. Only top-level failures carry a
/// module-relative `line:col`; the rest are anchored at the start of the file.
fn parse_failure_diagnostics(source: &str, failures: &[String]) -> Vec<serde_json::Value> {
    failures
        .iter()
        .map(|failure| {
            let (line, start, end) = top_level_failure_position(failure)
                .and_then(|(line, char_col)| {
                    let text = source.lines().nth(line)?;
                    let start: usize = text.chars().take(char_col).map(char::len_utf16).sum();
                    let width = text.chars().nth(char_col).map_or(1, char::len_utf16);
                    Some((line, start, start + width))
                })
                .unwrap_or((0, 0, 1));
            serde_json::json!({
                "range": {
                    "start": { "line": line, "character": start },
                    "end": { "line": line, "character": end }
                },
                "severity": 1,
                "source": "mumei",
                "message": format!("Parse error: {failure}")
            })
        })
        .collect()
}

/// 0-based `(line, char column)` of a top-level failure. The parser's
/// location is the last ` at top level at ` in the message, because the
/// quoted token before it can contain the same text.
fn top_level_failure_position(failure: &str) -> Option<(usize, usize)> {
    let rest = failure.rsplit_once(" at top level at ")?.1;
    let location = rest
        .split(|c: char| c != ':' && !c.is_ascii_digit())
        .next()?;
    let (line, col) = location.split_once(':')?;
    let line: usize = line.parse().ok()?;
    let col: usize = col.parse().ok()?;
    Some((line.checked_sub(1)?, col.checked_sub(1)?))
}

/// ソースコードをパースして diagnostics を生成
fn diagnose(uri: &str, source: &str, cache: &mut DocumentVerification) -> Vec<serde_json::Value> {
    let path = uri_to_path(uri);
    if let Some(path) = path.as_deref() {
        if let Ok(language) = agent::infer_code_language(path) {
            let mut diagnostics = Vec::new();
            append_agent_code_diagnostics(uri, source, path, &language, &mut diagnostics);
            return diagnostics;
        }
    }

    // Phase 1: パースできるか（`mumei verify` と同じ checked parser）
    let items = match parser::parse_module_checked(source) {
        Ok(items) => items,
        Err(failures) => {
            // Verification would only repeat the syntax error, but intent
            // drift and spec health still apply to whatever parses.
            let mut diagnostics = parse_failure_diagnostics(source, &failures);
            let items = parser::parse_module(source);
            append_intent_drift_diagnostics(source, &items, &mut diagnostics);
            if let Some(path) = path.as_deref() {
                if path.extension().and_then(|ext| ext.to_str()) == Some("mm") {
                    append_agent_spec_diagnostics(uri, source, &mut diagnostics);
                }
            }
            return diagnostics;
        }
    };
    let mut diagnostics = Vec::new();

    // ソースが空でない場合にアイテムが0個 → パースエラーの可能性
    let trimmed = source.trim();
    if !trimmed.is_empty() && items.is_empty() && !trimmed.starts_with("//") {
        diagnostics.push(serde_json::json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 1 }
            },
            "severity": 1,
            "source": "mumei",
            "message": "Parse error: no valid items found. Check syntax."
        }));
        return diagnostics;
    }

    // Phase 2: Z3 検証 diagnostics（file:// URI の場合のみ実行）
    if let Some(path) = path.as_deref() {
        let mut live_pending_atom: Option<String> = None;
        let LspLiveVerification {
            settled: live_settled,
            failure: live_failure,
            atoms,
        } = verify_source_for_lsp(path, source);
        cache.atoms = atoms;
        if let Some(failure) = live_failure {
            let LspVerifyFailure {
                error: e,
                atom: failed_atom,
                escalation,
                atom_key,
                counterexample,
                counterexample_provenance,
            } = failure;
            let status = &cache.atoms[&atom_key];
            let inconclusive = status.inconclusive();
            let detail = e.to_detail();
            // ErrorDetail の Span から直接位置を取得（substring マッチ不要）
            let (line, col) = if detail.span.line > 0 {
                (
                    detail.span.line.saturating_sub(1),
                    detail.span.col.saturating_sub(1),
                )
            } else if atom_key.0 > 0 {
                (atom_key.0 - 1, atom_key.1.saturating_sub(1))
            } else {
                find_error_position(&items, &detail.message)
            };
            let col = source.lines().nth(line).map_or(col, |text| {
                text.chars().take(col).map(char::len_utf16).sum()
            });
            // Feature 3f: Build relatedInformation from MumeiError's #[related] field
            let related_info = build_related_information(uri, &e);
            // Plan 10 (Task 5C): Surface Z3 counter-example in the diagnostic.
            //   - Append "Counter-example: a = 1, b = 2" to the message.
            //   - Stash the structured CE under `data.counterexample` so the
            //     editor extension can render inline ghost-text decorations.
            let mut message = format!("{}", detail);
            // The editor previously reported the Z3 verdict without saying
            // whether the atom is routed to mumei-lean. Escalation state is
            // what tells the reader if a red squiggle is terminal or waiting
            // on the Lean fidelity check.
            let escalation_data = escalation.as_ref().map(|classification| {
                live_pending_atom = failed_atom.clone();
                let reason = classification
                    .escalation_reason
                    .as_ref()
                    .map(|reason| reason.as_str().to_string());
                message.push_str(&format!(
                    "\n\nLean escalation: pending (z3 {}{})",
                    classification.z3_result_class,
                    reason
                        .as_deref()
                        .map(|r| format!(", reason {}", r))
                        .unwrap_or_default()
                ));
                serde_json::json!({
                    "status": "pending",
                    "atom": failed_atom,
                    "z3_result_class": classification.z3_result_class,
                    "escalation_reason": reason,
                })
            });
            if let Some(ce) = &counterexample {
                if let Some(obj) = ce.as_object() {
                    let ce_parts: Vec<String> = obj
                        .iter()
                        .map(|(k, v)| {
                            let value_str = v
                                .as_str()
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| v.to_string());
                            format!("{} = {}", k, value_str)
                        })
                        .collect();
                    // Some verification errors (trait law violation, match
                    // exhaustiveness, division by zero) already embed a
                    // "Counter-example: …" line in their `msg`. Skip appending
                    // a second one to avoid duplicate output in editor
                    // diagnostic panels. The structured `data.counterexample`
                    // field is still attached below for VS Code decorations.
                    if !ce_parts.is_empty() && !message.contains("Counter-example:") {
                        message.push_str(&format!("\n\nCounter-example: {}", ce_parts.join(", ")));
                    }
                }
            }
            message.push_str(&format!("\n\nVerification: {}", status.label()));
            if let Some(explanation) = &status.explanation {
                message.push_str(&format!("\n\nFailure explainer\n{explanation}"));
            }
            let range = lsp_range(line, col, line, col + 1);
            cache.failure_range = Some((atom_key, range.clone()));
            let mut diag = serde_json::json!({
                "range": range,
                "severity": if inconclusive { 2 } else { 1 },
                "source": "mumei-z3",
                "message": message
            });
            if !related_info.is_empty() {
                diag["relatedInformation"] = serde_json::json!(related_info);
            }
            let mut data = status.data();
            if let Some(ce) = counterexample {
                data["counterexample"] = ce;
            }
            if let Some(provenance) = counterexample_provenance {
                data["counterexample_provenance"] = provenance;
            }
            if let Some(lean) = escalation_data {
                data["lean_escalation"] = lean;
            }
            diag["data"] = data;
            diagnostics.push(diag);
        }
        append_certificate_lean_escalation_diagnostics(
            path,
            source,
            &items,
            live_pending_atom.as_deref(),
            &live_settled,
            &mut diagnostics,
        );
    }

    append_intent_drift_diagnostics(source, &items, &mut diagnostics);
    if let Some(path) = path.as_deref() {
        if path.extension().and_then(|ext| ext.to_str()) == Some("mm") {
            append_agent_spec_diagnostics(uri, source, &mut diagnostics);
        }
    }

    diagnostics
}

struct SpecComment {
    line: usize,
    value_start: usize,
    line_end: usize,
    text: String,
}

fn append_agent_code_diagnostics(
    uri: &str,
    source: &str,
    path: &Path,
    language: &str,
    diagnostics: &mut Vec<serde_json::Value>,
) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("tmp");
    let Ok(input_path) = write_lsp_tempfile(source, ext) else {
        return;
    };
    let report = agent::validate_code(&input_path, language);
    let _ = std::fs::remove_file(&input_path);
    let Ok(report) = report else {
        return;
    };

    append_agent_issue_diagnostics(
        uri,
        &report.verification_violations,
        "verification_violations",
        &report.next_steps,
        1,
        None,
        diagnostics,
    );
    append_agent_issue_diagnostics(
        uri,
        &report.cross_validation_gaps,
        "cross_validation_gaps",
        &report.next_steps,
        2,
        None,
        diagnostics,
    );

    if let Some(status) = report.verification_status.as_deref() {
        if status != "verified" {
            let severity = match status {
                "refuted" => 1,
                _ => 2,
            };
            let related_info =
                agent_next_step_related_information(uri, 0, 0, 0, &report.next_steps);
            diagnostics.push(serde_json::json!({
                "range": {
                    "start": { "line": 0, "character": 0 },
                    "end": { "line": 0, "character": 0 }
                },
                "severity": severity,
                "source": "mumei-agent",
                "message": format!("verification_status: {}", status),
                "relatedInformation": related_info
            }));
        }
    }
}

fn append_agent_spec_diagnostics(
    uri: &str,
    source: &str,
    diagnostics: &mut Vec<serde_json::Value>,
) {
    let spec_comments = extract_spec_comments(source);
    if spec_comments.is_empty() {
        return;
    }

    let Ok(input_path) = write_lsp_spec_tempfile(&spec_comments) else {
        return;
    };
    let report = agent::validate_spec(&input_path);
    let _ = std::fs::remove_file(&input_path);
    let Ok(report) = report else {
        return;
    };

    let spec_diagnostics_before = diagnostics.len();
    append_agent_issue_diagnostics(
        uri,
        &report.spec_health_issues,
        "spec_health_issues",
        &report.next_steps,
        1,
        Some(&spec_comments),
        diagnostics,
    );
    let cross_diagnostics_before = diagnostics.len();
    append_agent_issue_diagnostics(
        uri,
        &report.cross_validation_gaps,
        "cross_validation_gaps",
        &report.next_steps,
        2,
        Some(&spec_comments),
        diagnostics,
    );

    if !report.success
        && diagnostics.len() == spec_diagnostics_before
        && diagnostics.len() == cross_diagnostics_before
    {
        diagnostics.push(serde_json::json!({
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": 0, "character": 0 }
            },
            "severity": 1,
            "source": "mumei-agent",
            "message": "spec validation failed",
            "relatedInformation": agent_next_step_related_information(
                uri, 0, 0, 0, &report.next_steps
            )
        }));
    }
}

fn append_agent_issue_diagnostics(
    uri: &str,
    issues: &[serde_json::Value],
    bucket: &str,
    next_steps: &[serde_json::Value],
    default_severity: u64,
    spec_comments: Option<&[SpecComment]>,
    diagnostics: &mut Vec<serde_json::Value>,
) {
    for issue in issues {
        let (line, character, end_character) = issue_position(issue, spec_comments);
        let message = agent_issue_message(bucket, issue, next_steps);
        diagnostics.push(serde_json::json!({
            "range": {
                "start": { "line": line, "character": character },
                "end": { "line": line, "character": end_character.max(character + 1) }
            },
            "severity": agent_issue_severity(issue, default_severity),
            "source": "mumei-agent",
            "message": message,
            "relatedInformation": agent_next_step_related_information(
                uri,
                line,
                character,
                end_character.max(character + 1),
                next_steps
            )
        }));
    }
}

fn extract_spec_comments(source: &str) -> Vec<SpecComment> {
    source
        .lines()
        .enumerate()
        .filter_map(|(line_idx, line)| {
            let prefix_start = line.find("/// spec:")?;
            if !line[..prefix_start].trim().is_empty() {
                return None;
            }
            let value_start = prefix_start + "/// spec:".len();
            Some(SpecComment {
                line: line_idx,
                value_start,
                line_end: line.len(),
                text: line[value_start..].trim().to_string(),
            })
        })
        .collect()
}

fn write_lsp_spec_tempfile(spec_comments: &[SpecComment]) -> Result<PathBuf, std::io::Error> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut path = std::env::temp_dir();
    path.push(format!("mumei-lsp-spec-{}-{}.txt", std::process::id(), now));
    let body = spec_comments
        .iter()
        .map(|spec| spec.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(&path, body)?;
    Ok(path)
}

fn write_lsp_tempfile(source: &str, extension: &str) -> Result<PathBuf, std::io::Error> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut path = std::env::temp_dir();
    path.push(format!(
        "mumei-lsp-code-{}-{}.{}",
        std::process::id(),
        now,
        extension
    ));
    std::fs::write(&path, source)?;
    Ok(path)
}

fn agent_issue_message(
    bucket: &str,
    issue: &serde_json::Value,
    next_steps: &[serde_json::Value],
) -> String {
    let mut message = format!("{}: {}", bucket, agent_issue_summary(issue));
    let steps = format_next_steps(next_steps);
    if !steps.is_empty() {
        message.push_str("\nnext_steps:");
        for step in steps {
            message.push_str("\n- ");
            message.push_str(&step);
        }
    }
    message
}

fn agent_issue_summary(issue: &serde_json::Value) -> String {
    if let Some(object) = issue.as_object() {
        let kind = object
            .get("kind")
            .or_else(|| object.get("type"))
            .and_then(serde_json::Value::as_str);
        let message = object
            .get("message")
            .or_else(|| object.get("detail"))
            .or_else(|| object.get("description"))
            .or_else(|| object.get("title"))
            .and_then(serde_json::Value::as_str);
        return match (kind, message) {
            (Some(kind), Some(message)) => format!("{}: {}", kind, message),
            (Some(kind), None) => kind.to_string(),
            (None, Some(message)) => message.to_string(),
            (None, None) => serde_json::to_string(issue).unwrap_or_else(|_| issue.to_string()),
        };
    }

    issue
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| issue.to_string())
}

fn format_next_steps(next_steps: &[serde_json::Value]) -> Vec<String> {
    next_steps
        .iter()
        .map(|step| {
            step.get("command")
                .or_else(|| step.get("message"))
                .or_else(|| step.get("action"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .or_else(|| step.as_str().map(str::to_string))
                .unwrap_or_else(|| serde_json::to_string(step).unwrap_or_else(|_| step.to_string()))
        })
        .collect()
}

fn agent_next_step_related_information(
    uri: &str,
    line: usize,
    character: usize,
    end_character: usize,
    next_steps: &[serde_json::Value],
) -> Vec<serde_json::Value> {
    format_next_steps(next_steps)
        .into_iter()
        .map(|step| {
            serde_json::json!({
                "location": {
                    "uri": uri,
                    "range": {
                        "start": { "line": line, "character": character },
                        "end": { "line": line, "character": end_character }
                    }
                },
                "message": format!("next_steps: {}", step)
            })
        })
        .collect()
}

fn agent_issue_severity(issue: &serde_json::Value, default_severity: u64) -> u64 {
    let text = [
        "severity",
        "level",
        "importance",
        "kind",
        "type",
        "category",
        "message",
    ]
    .iter()
    .filter_map(|key| issue.get(key).and_then(serde_json::Value::as_str))
    .collect::<Vec<_>>()
    .join(" ")
    .to_ascii_lowercase();

    if text.contains("error")
        || text.contains("critical")
        || text.contains("fatal")
        || text.contains("violation")
        || text.contains("contradiction")
        || text.contains("unsat")
    {
        1
    } else if text.contains("warn") || text.contains("gap") || text.contains("drift") {
        2
    } else if text.contains("info") {
        3
    } else if text.contains("hint") {
        4
    } else {
        default_severity
    }
}

fn issue_position(
    issue: &serde_json::Value,
    spec_comments: Option<&[SpecComment]>,
) -> (usize, usize, usize) {
    if let Some(spec_comments) = spec_comments {
        let spec_index = issue_line(issue).and_then(|line| {
            if line == 0 {
                Some(0)
            } else {
                line.checked_sub(1)
            }
        });
        let spec = spec_index
            .and_then(|index| spec_comments.get(index))
            .or_else(|| spec_comments.first());
        if let Some(spec) = spec {
            let character = issue_column(issue)
                .map(|column| spec.value_start + column.saturating_sub(1))
                .unwrap_or(spec.value_start);
            return (spec.line, character, spec.line_end);
        }
    }

    let line = issue_line(issue).map(one_based_to_zero_based).unwrap_or(0);
    let character = issue_column(issue)
        .map(one_based_to_zero_based)
        .unwrap_or(0);
    (line, character, character + 1)
}

fn issue_line(issue: &serde_json::Value) -> Option<usize> {
    issue_position_value(issue, &["line", "source_line", "start_line", "line_number"])
        .or_else(|| issue.pointer("/location/line").and_then(json_usize))
        .or_else(|| issue.pointer("/location/source_line").and_then(json_usize))
        .or_else(|| issue.pointer("/range/start/line").and_then(json_usize))
        .or_else(|| issue.pointer("/span/start/line").and_then(json_usize))
}

fn issue_column(issue: &serde_json::Value) -> Option<usize> {
    issue_position_value(
        issue,
        &[
            "column",
            "source_column",
            "col",
            "character",
            "start_column",
            "start_col",
        ],
    )
    .or_else(|| issue.pointer("/location/column").and_then(json_usize))
    .or_else(|| {
        issue
            .pointer("/location/source_column")
            .and_then(json_usize)
    })
    .or_else(|| issue.pointer("/location/col").and_then(json_usize))
    .or_else(|| issue.pointer("/range/start/character").and_then(json_usize))
    .or_else(|| issue.pointer("/range/start/column").and_then(json_usize))
    .or_else(|| issue.pointer("/span/start/character").and_then(json_usize))
    .or_else(|| issue.pointer("/span/start/column").and_then(json_usize))
}

fn issue_position_value(issue: &serde_json::Value, keys: &[&str]) -> Option<usize> {
    keys.iter()
        .find_map(|key| issue.get(key).and_then(json_usize))
}

fn json_usize(value: &serde_json::Value) -> Option<usize> {
    value
        .as_u64()
        .and_then(|number| usize::try_from(number).ok())
        .or_else(|| {
            value
                .as_i64()
                .and_then(|number| usize::try_from(number).ok())
        })
}

fn one_based_to_zero_based(value: usize) -> usize {
    value.saturating_sub(1)
}

/// エラーメッセージから関連する atom の Span 情報を検索し、行・列を返す。
/// マッチしない場合は (0, 0) にフォールバックする。
fn find_error_position(items: &[parser::Item], error_msg: &str) -> (usize, usize) {
    // エラーメッセージに atom 名が独立した識別子として含まれている場合、その atom の Span を使用
    for item in items {
        if let parser::Item::Atom(atom) = item {
            if error_mentions_atom(error_msg, &atom.name) && atom.span.line > 0 {
                // LSP は 0-indexed なので 1-indexed の Span から変換
                return (
                    atom.span.line.saturating_sub(1),
                    atom.span.col.saturating_sub(1),
                );
            }
        }
    }
    (0, 0)
}

fn error_mentions_atom(error_msg: &str, atom_name: &str) -> bool {
    let msg: Vec<char> = error_msg.chars().collect();
    let atom: Vec<char> = atom_name.chars().collect();
    if atom.is_empty() {
        return false;
    }

    let mut i = 0;
    while i + atom.len() <= msg.len() {
        if msg[i..i + atom.len()] == atom[..]
            && (i == 0 || !is_ident_char(msg[i - 1]))
            && (i + atom.len() == msg.len() || !is_ident_char(msg[i + atom.len()]))
        {
            return true;
        }
        i += 1;
    }
    false
}

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn uri_to_path(uri: &str) -> Option<std::path::PathBuf> {
    uri.strip_prefix("file://").map(std::path::PathBuf::from)
}

type AtomKey = (usize, usize);

fn atom_key(atom: &parser::Atom) -> AtomKey {
    (atom.span.line, atom.span.col)
}

#[derive(Default)]
struct DocumentVerification {
    version: Option<i64>,
    atoms: HashMap<AtomKey, AtomVerification>,
    failure_range: Option<(AtomKey, Value)>,
}

impl DocumentVerification {
    fn new(text_document: &Value) -> Self {
        Self {
            version: text_document["version"].as_i64(),
            ..Self::default()
        }
    }
}

struct AtomVerification {
    scope: String,
    status: &'static str,
    feedback: Option<StructuredFeedback>,
    failure_triage: Option<Value>,
    explanation: Option<String>,
}

impl AtomVerification {
    fn inconclusive(&self) -> bool {
        matches!(
            self.feedback
                .as_ref()
                .map(|feedback| feedback.outcome_class),
            Some(
                OutcomeClass::Timeout
                    | OutcomeClass::ResourceLimit
                    | OutcomeClass::UnsupportedFragment
                    | OutcomeClass::Unknown
            )
        )
    }

    fn label(&self) -> String {
        let status = if self.inconclusive() {
            format!("inconclusive ({})", self.status)
        } else {
            self.status.to_string()
        };
        format!("{status} [scope: {}]", self.scope)
    }

    fn data(&self) -> Value {
        let mut data = json!({
            "verification_status": {
                "status": self.status,
                "scope": self.scope,
                "label": self.label(),
                "inconclusive": self.inconclusive(),
            }
        });
        if let Some(triage) = &self.failure_triage {
            data["failure_triage"] = triage.clone();
        }
        data
    }
}

/// A failed LSP verification, together with the Lean escalation routing that
/// `mumei verify` would apply to the same atom.
struct LspVerifyFailure {
    error: verification::MumeiError,
    atom: Option<String>,
    atom_key: AtomKey,
    escalation: Option<verification::LeanEscalationClassification>,
    counterexample: Option<Value>,
    counterexample_provenance: Option<Value>,
}

/// Outcome of the in-process verification pass over a buffer.
struct LspLiveVerification {
    /// Atoms Z3 proved in this run whose classification does not route them
    /// to mumei-lean: nothing about them is pending, whatever a sibling
    /// certificate recorded. An atom Z3 proved but that still escalates
    /// (outside the decidable fragment, `trusted`) is deliberately absent.
    settled: BTreeSet<String>,
    atoms: HashMap<AtomKey, AtomVerification>,
    /// The first failing atom, if any; verification stops there.
    failure: Option<LspVerifyFailure>,
}

fn settled_without_lean(atom: &parser::Atom, module_env: &verification::ModuleEnv) -> bool {
    !verification::classify_atom_for_lean_escalation(atom, module_env, "unsat", "verified")
        .should_escalate
}

fn is_lsp_input_error(atom: &parser::Atom, error: &verification::MumeiError) -> bool {
    verification::unsupported_semantics_value(atom).is_some()
        || error.is_encoding_error()
        || !matches!(error, verification::MumeiError::VerificationError { .. })
}

fn classify_lsp_failure(
    atom: &parser::Atom,
    module_env: &verification::ModuleEnv,
    error: &verification::MumeiError,
) -> (String, Option<verification::LeanEscalationClassification>) {
    if is_lsp_input_error(atom, error) {
        return ("skipped".to_string(), None);
    }
    let error_text = error.to_detail().message;
    let is_unverifiable = verification::is_unverifiable_error_message(&error_text);
    let z3_result = if is_unverifiable {
        "skipped".to_string()
    } else {
        verification::z3_result_from_error_message(&error_text)
            .unwrap_or("sat")
            .to_string()
    };
    let status = if is_unverifiable {
        "unverifiable"
    } else {
        "failed"
    };
    let classification =
        verification::classify_atom_for_lean_escalation(atom, module_env, &z3_result, status);
    (
        z3_result,
        classification.should_escalate.then_some(classification),
    )
}

fn lsp_failure_feedback(
    atom: &parser::Atom,
    error: &verification::MumeiError,
    report: Option<&Value>,
    z3_result: &str,
) -> StructuredFeedback {
    let mut feedback = structured_feedback_for_error(
        report.filter(|report| report_matches_error(report, error, z3_result)),
        &atom.span,
        infer_failure_type_from_error(error, &error.to_detail().message),
        error,
    );
    let outcome = match z3_result {
        _ if is_lsp_input_error(atom, error) => OutcomeClass::EncodingError,
        "timeout" => OutcomeClass::Timeout,
        "resource_limit"
        | verification::TEMPORAL_MERGE_BUDGET_EXCEEDED
        | verification::TEMPORAL_STATE_LIMIT_EXCEEDED => OutcomeClass::ResourceLimit,
        _ if crate::commands::verify::is_solver_inconclusive(z3_result)
            && !matches!(
                feedback.outcome_class,
                OutcomeClass::Timeout
                    | OutcomeClass::ResourceLimit
                    | OutcomeClass::UnsupportedFragment
            ) =>
        {
            OutcomeClass::Unknown
        }
        _ if feedback.outcome_class == OutcomeClass::Unknown
            && error.verdict() != Some(verification::VerdictKind::Inconclusive)
            && error.solver_unknown_reason().is_none() =>
        {
            OutcomeClass::EncodingError
        }
        _ => feedback.outcome_class,
    };
    if outcome != feedback.outcome_class {
        feedback.set_outcome_class(outcome);
    }
    if feedback.error_type.is_none() && crate::commands::verify::is_solver_inconclusive(z3_result) {
        if let Some(triage) = &feedback.failure_triage {
            feedback.feedback_instruction = triage.guidance.join(" ");
        }
    }
    feedback
}

fn record_lsp_atom(
    live: &mut LspLiveVerification,
    atom: &parser::Atom,
    module_env: &mut verification::ModuleEnv,
    output_dir: &Path,
) -> bool {
    if module_env.is_verified(&atom.name) {
        return true;
    }
    let config = verification::VerificationConfig {
        timeout_ms: 5000,
        ..Default::default()
    };
    let scope = verify_human::atom_scope(
        atom,
        verification::atom_requires_bitvector_semantics_in_module(atom, module_env),
        config.ieee754_f64,
    );
    let hir_atom = mumei_core::hir::lower_atom_to_hir(atom);
    let (result, report) = verification::with_visualizer_report_capture(true, || {
        verification::verify_with_verification_config(&hir_atom, output_dir, module_env, &config)
    });
    let _ = verification::take_solver_runtime(&atom.name);
    let key = atom_key(atom);
    let mut verification = AtomVerification {
        scope,
        status: "not checked",
        feedback: None,
        failure_triage: None,
        explanation: None,
    };
    if let Err(error) = result {
        let (z3_result, escalation) = classify_lsp_failure(atom, module_env, &error);
        let mut report = report.filter(|report| {
            report["atom"] == atom.name && report_matches_error(report, &error, &z3_result)
        });
        let mut feedback = lsp_failure_feedback(atom, &error, report.as_ref(), &z3_result);
        verification.status = match feedback.outcome_class {
            OutcomeClass::Passed => "verification error",
            OutcomeClass::Refuted => "refuted",
            OutcomeClass::ContradictorySpec => "contradictory spec",
            OutcomeClass::Vacuous => "vacuous spec",
            OutcomeClass::Timeout => "timeout",
            OutcomeClass::ResourceLimit => "resource_limit",
            OutcomeClass::UnsupportedFragment => "unsupported",
            OutcomeClass::EncodingError => "encoding error",
            OutcomeClass::Unknown => "unknown",
        };
        let (counterexample, counterexample_provenance) = match &error {
            verification::MumeiError::VerificationError {
                counterexample,
                counterexample_provenance,
                ..
            } if feedback.outcome_class == OutcomeClass::Refuted => (
                counterexample.clone(),
                counterexample_provenance.as_deref().cloned(),
            ),
            _ => (None, None),
        };
        if let Some(counterexample) = &counterexample {
            report.get_or_insert_with(|| json!({}))["counterexample"] = counterexample.clone();
        }
        if let Some(provenance) = &counterexample_provenance {
            report.get_or_insert_with(|| json!({}))["counterexample_provenance"] =
                provenance.clone();
        }
        let report = report.as_ref();
        let inputs = report.and_then(|report| report["counterexample"].as_object());
        mumei_core::repair_candidates::search(&mut feedback, atom, inputs, module_env, &config);
        if let Some(triage) = &feedback.failure_triage {
            let mut data = json!(triage);
            data["violated_clause"] = json!(feedback.failed_clause);
            data["violated_clause_label"] = json!(feedback.failed_clause_label);
            if feedback.outcome_class == OutcomeClass::Refuted {
                data["counterexample_inputs"] = feedback
                    .reconstruction_loss
                    .as_ref()
                    .filter(|loss| !loss.counter_example.is_empty())
                    .map(|loss| json!(loss.counter_example))
                    .or_else(|| inputs.map(|inputs| json!(inputs)))
                    .unwrap_or(Value::Null);
            }
            data["likely_cause"] = json!(verify_human::likely_cause(&feedback, report));
            data["next_actions"] = json!(verify_human::next_actions(
                &feedback,
                feedback.error_type.as_deref() == Some("cover_unreachable"),
            ));
            let lines = verify_human::failure_triage_lines(
                &atom.name,
                &verification.scope,
                &feedback,
                report,
                &z3_result,
            );
            verification.explanation = Some(
                std::iter::once(format!(
                    "Category: {}",
                    data["category"].as_str().unwrap_or("")
                ))
                .chain(
                    lines
                        .iter()
                        .skip(1)
                        .map(|line| line.trim_start().to_string()),
                )
                .collect::<Vec<_>>()
                .join("\n"),
            );
            verification.failure_triage = Some(data);
        }
        verification.feedback = Some(feedback);
        live.atoms.insert(key, verification);
        live.failure = Some(LspVerifyFailure {
            error,
            atom: Some(atom.name.clone()),
            atom_key: key,
            escalation,
            counterexample,
            counterexample_provenance,
        });
        return false;
    }

    if !atom.type_params.is_empty() {
        return true;
    }
    module_env.mark_verified(&atom.name);
    let settled = settled_without_lean(atom, module_env);
    if settled {
        live.settled.insert(atom.name.clone());
    }
    verification.status = match atom.trust_level {
        parser::TrustLevel::Trusted => "trusted (body not checked)",
        parser::TrustLevel::Unverified => "declared unverified",
        parser::TrustLevel::Verified if !settled => "Z3 checks passed; Lean escalation candidate",
        parser::TrustLevel::Verified
            if atom
                .clause_modes
                .iter()
                .any(|mode| mode.mode == parser::ClauseTrustMode::Assume) =>
        {
            "checked with assumed clauses"
        }
        parser::TrustLevel::Verified => "verified",
    };
    live.atoms.insert(key, verification);
    true
}

/// ソースコードを in-process でパース → Z3 検証し、最初のエラーを返す。
/// mumei.toml を上方探索してプロジェクトルートを決定し、依存パッケージも解決する。
fn verify_source_for_lsp(path: &std::path::Path, source: &str) -> LspLiveVerification {
    let mut live = LspLiveVerification {
        settled: BTreeSet::new(),
        atoms: HashMap::new(),
        failure: None,
    };
    let items = parser::parse_module(source);
    if items.is_empty() {
        return live;
    }

    let mut module_env = verification::ModuleEnv::new();
    verification::register_builtin_traits(&mut module_env);
    verification::register_builtin_effects(&mut module_env);

    // mumei.toml を探してプロジェクトルートを決定
    let base_dir = path.parent().unwrap_or(std::path::Path::new("."));
    let _ = mumei_core::resolver::resolve_prelude(base_dir, &mut module_env);

    // mumei.toml があれば依存パッケージも解決（ジャンプ先の定義が利用可能になる）
    if let Some((proj_dir, manifest)) = mumei_core::manifest::find_and_load() {
        let _ = mumei_core::resolver::resolve_manifest_dependencies(
            &manifest,
            &proj_dir,
            &mut module_env,
        );
    }

    let _ = mumei_core::resolver::resolve_imports(&items, base_dir, &mut module_env);

    for item in &items {
        match item {
            parser::Item::TypeDef(t) => module_env.register_type(t),
            parser::Item::StructDef(s) => module_env.register_struct(s),
            parser::Item::EnumDef(e) => module_env.register_enum(e),
            parser::Item::Atom(a) => module_env.register_atom(a),
            parser::Item::TraitDef(t) => module_env.register_trait(t),
            parser::Item::ImplDef(i) => module_env.register_impl(i),
            parser::Item::ResourceDef(r) => module_env.register_resource(r),
            parser::Item::Import(_) => {}
            parser::Item::ExternBlock(_) => {}
            parser::Item::EffectDef(e) => module_env.register_effect(e),
            parser::Item::CapabilityDef(c) => module_env.register_capability(c),
            parser::Item::ImplBlock(ib) => {
                for method in &ib.methods {
                    let mut qualified = method.clone();
                    qualified.name = format!("{}::{}", ib.struct_name, method.name);
                    module_env.register_atom(&qualified);
                }
            }
        }
    }

    let output = tempfile::tempdir();
    let output_dir = output
        .as_ref()
        .map_or_else(|_| Path::new("."), |dir| dir.path());
    for item in &items {
        match item {
            parser::Item::Atom(atom) => {
                if !record_lsp_atom(&mut live, atom, &mut module_env, output_dir) {
                    return live;
                }
            }
            parser::Item::ImplBlock(ib) => {
                for method in &ib.methods {
                    let mut qualified_method = method.clone();
                    qualified_method.name = format!("{}::{}", ib.struct_name, method.name);
                    if !record_lsp_atom(&mut live, &qualified_method, &mut module_env, output_dir) {
                        return live;
                    }
                }
            }
            _ => {}
        }
    }

    live
}

/// Feature 3f: Extract related diagnostic information from MumeiError for LSP relatedInformation.
/// Maps RelatedDiagnostic entries to LSP DiagnosticRelatedInformation format.
///
/// Uses `RelatedDiagnostic.original_span` (parser::Span with 1-indexed line/col) for precise
/// positioning. This works even when source text is empty (e.g., in the LSP path where
/// `with_source()` has not been called), because line/col are resolved directly from the
/// parser Span without needing to scan source text.
fn build_related_information(
    uri: &str,
    error: &verification::MumeiError,
) -> Vec<serde_json::Value> {
    let related_spans = match error {
        verification::MumeiError::VerificationError { related, .. }
        | verification::MumeiError::CodegenError { related, .. }
        | verification::MumeiError::TypeError { related, .. } => related,
        verification::MumeiError::ContractMutation { .. } => return Vec::new(),
    };
    related_spans
        .iter()
        .map(|r| {
            // Use original_span (parser::Span) for line/col resolution.
            // parser::Span is 1-indexed; LSP expects 0-indexed.
            let (line, character) = if r.original_span.line > 0 {
                (
                    r.original_span.line.saturating_sub(1),
                    r.original_span.col.saturating_sub(1),
                )
            } else {
                // Fallback: try byte offset conversion from source text
                let source_text = r.src.inner().as_str();
                let byte_offset = r.span.offset();
                byte_offset_to_line_col(source_text, byte_offset)
            };
            // Use the RelatedDiagnostic's own file name when available,
            // falling back to the primary diagnostic's URI for same-file spans.
            let related_uri = {
                let name = r.original_span.file.as_str();
                if !name.is_empty() {
                    format!("file://{}", name)
                } else {
                    let src_name = r.src.name();
                    if !src_name.is_empty() && src_name != "<unknown>" {
                        format!("file://{}", src_name)
                    } else {
                        uri.to_string()
                    }
                }
            };
            serde_json::json!({
                "location": {
                    "uri": related_uri,
                    "range": {
                        "start": { "line": line, "character": character },
                        "end": { "line": line, "character": character + 1 }
                    }
                },
                "message": format!("{}: {}", r.label, r.msg)
            })
        })
        .collect()
}

/// Convert a byte offset within `source` to a 0-indexed (line, character) pair.
/// `character` is in UTF-16 code units, as required by the LSP spec —
/// astral-plane characters (e.g. emoji) count as 2, not 1.
/// Falls back to (0, 0) when the source is empty or the offset is out of range.
fn byte_offset_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let mut line: usize = 0;
    let mut col: usize = 0;
    for (idx, ch) in source.char_indices() {
        if idx >= byte_offset {
            break;
        }
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += ch.len_utf16();
        }
    }
    (line, col)
}

/// Convert an LSP `character` (UTF-16 code units) to a `chars()` index
/// within `line`. Returns `None` when the position lands mid-surrogate
/// pair or past the line end.
fn utf16_col_to_char_idx(line: &str, character: usize) -> Option<usize> {
    let mut utf16_col = 0;
    for (char_idx, ch) in line.chars().enumerate() {
        if utf16_col == character {
            return Some(char_idx);
        }
        if utf16_col > character {
            return None;
        }
        utf16_col += ch.len_utf16();
    }
    if utf16_col == character {
        Some(line.chars().count())
    } else {
        None
    }
}

/// Hover 用: 指定行付近の atom を探し、requires/ensures を markdown で返す
fn document_atoms(items: &[parser::Item]) -> impl Iterator<Item = &parser::Atom> {
    items.iter().flat_map(|item| match item {
        parser::Item::Atom(atom) => std::slice::from_ref(atom),
        parser::Item::ImplBlock(imp) => &imp.methods,
        _ => &[],
    })
}

fn build_hover(
    source: &str,
    line: usize,
    character: usize,
    cache: Option<&DocumentVerification>,
) -> Option<String> {
    let items = parser::parse_module(source);
    let diagnostic_atom = cache.and_then(|cache| {
        let (key, range) = cache.failure_range.as_ref()?;
        (range["start"]["line"].as_u64()? == line as u64).then_some(*key)
    });
    let column = source
        .lines()
        .nth(line)
        .and_then(|text| utf16_col_to_char_idx(text, character))
        .map(|index| index + 1);
    let same_line = || document_atoms(&items).filter(|atom| atom.span.line == line + 1);
    let a = column
        .and_then(|col| {
            same_line()
                .filter(|atom| atom.span.col <= col)
                .max_by_key(|atom| atom.span.col)
        })
        .or_else(|| same_line().next())
        .or_else(|| document_atoms(&items).find(|atom| Some(atom_key(atom)) == diagnostic_atom))?;
    let mut md = format!(
        "### atom {}\n\n**requires**:\n```\n{}\n```\n\n**ensures**:\n```\n{}\n```",
        a.name,
        a.requires.trim(),
        a.ensures.trim()
    );
    let clause_labels = format_clause_labels(a);
    if !clause_labels.is_empty() {
        md.push_str(&format!(
            "\n\n**labeled clauses**:\n```\n{clause_labels}\n```"
        ));
    }
    if !a.effects.is_empty() {
        let effects = a
            .effects
            .iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>();
        md.push_str(&format!("\n\n**effects**: `[{}]`", effects.join(", ")));
    }
    if let Some(status) = cache.and_then(|cache| cache.atoms.get(&atom_key(a))) {
        md.push_str(&format!("\n\n**Verification:** {}", status.label()));
        if let Some(explanation) = &status.explanation {
            md.push_str("\n\n#### Failure explainer\n");
            for line in explanation.lines() {
                md.push_str(&format!("\n    {line}"));
            }
        }
    }
    Some(md)
}

fn format_clause_labels(atom: &parser::Atom) -> String {
    atom.clause_labels
        .iter()
        .map(|clause_label| {
            let kind = match &clause_label.kind {
                parser::ClauseKind::Requires => "requires",
                parser::ClauseKind::Ensures => "ensures",
            };
            format!(
                "{} {}: {};",
                kind,
                serde_json::json!(clause_label.label.as_str()),
                clause_label.clause
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// =============================================================================
// CodeLens (textDocument/codeLens)
// =============================================================================

fn build_code_lenses(
    source: &str,
    uri: &str,
    cache: Option<&DocumentVerification>,
) -> serde_json::Value {
    let items = parser::parse_module(source);
    let mut lenses: Vec<serde_json::Value> = Vec::new();

    for atom in document_atoms(&items) {
        push_atom_code_lenses(source, uri, atom, &mut lenses);
        if let Some(status) = cache.and_then(|cache| cache.atoms.get(&atom_key(atom))) {
            let mut data = status.data();
            data["kind"] = json!("verificationStatus");
            data["atom"] = json!(atom.name);
            lenses.push(json!({
                "range": atom_name_range(source, atom),
                "command": {
                    "title": format!("Verification: {}", status.label()),
                    "command": "mumei.showFailureExplainer",
                    "arguments": [uri, atom.name, data]
                },
                "data": data,
            }));
        }
    }

    serde_json::json!(lenses)
}

fn build_code_actions(
    source: &str,
    uri: &str,
    cache: &DocumentVerification,
    params: &Value,
    versioned_workspace_edits: bool,
) -> Value {
    if !uri_to_path(uri).is_some_and(|path| path.extension().is_some_and(|ext| ext == "mm"))
        || params
            .pointer("/context/only")
            .and_then(Value::as_array)
            .is_some_and(|kinds| !kinds.iter().any(|kind| kind == "quickfix" || kind == ""))
    {
        return json!([]);
    }
    let Some((atom_key, failure_range)) = &cache.failure_range else {
        return json!([]);
    };
    let Some(triage) = cache
        .atoms
        .get(atom_key)
        .and_then(|status| status.feedback.as_ref())
        .and_then(|feedback| feedback.failure_triage.as_ref())
    else {
        return json!([]);
    };
    let items = parser::parse_module(source);
    let Some(atom) = document_atoms(&items).find(|atom| self::atom_key(atom) == *atom_key) else {
        return json!([]);
    };
    let range = &params["range"];
    if !lsp_ranges_intersect(range, failure_range)
        && !lsp_ranges_intersect(range, &atom_name_range(source, atom))
    {
        return json!([]);
    }
    let actions: Vec<Value> = triage.repair_candidates.iter().filter_map(|candidate| {
        if candidate.weakens_contract || candidate.review_only {
            return Some(json!({
                "title": format!("Review repair: {} [review-only, weakens contract]", candidate.clause),
                "kind": "quickfix",
                "disabled": { "reason": candidate.rationale },
            }));
        }
        if candidate.validation != RepairValidationStatus::Validated
            || !matches!(candidate.kind, RepairCandidateKind::AddPrecondition | RepairCandidateKind::AddDomainGuard)
        {
            return None;
        }
        let text_edit = requires_insertion(source, atom, &candidate.clause)?;
        let edit = if versioned_workspace_edits {
            json!({
                "documentChanges": [{
                    "textDocument": { "uri": uri, "version": cache.version },
                    "edits": [text_edit],
                }]
            })
        } else {
            json!({ "changes": { uri: [text_edit] } })
        };
        Some(json!({
            "title": format!("Add requires: {} (validated for this atom; review caller impact)", candidate.clause),
            "kind": "quickfix",
            "edit": edit,
        }))
    }).collect();
    json!(actions)
}

fn lsp_ranges_intersect(left: &Value, right: &Value) -> bool {
    let point = |value: &Value| Some((value["line"].as_u64()?, value["character"].as_u64()?));
    match (
        point(&left["start"]),
        point(&left["end"]),
        point(&right["start"]),
        point(&right["end"]),
    ) {
        (Some(ls), Some(le), Some(rs), Some(re)) => ls <= re && rs <= le,
        _ => false,
    }
}

fn requires_insertion(source: &str, atom: &parser::Atom, clause: &str) -> Option<Value> {
    let tokens = Lexer::new(source).tokenize();
    let body = tokens
        .windows(2)
        .skip_while(|pair| (pair[0].line, pair[0].col) < atom_key(atom))
        .find(|pair| pair[0].token == Token::Body && pair[1].token == Token::Colon)?
        .first()?;
    let line_index = body.line.checked_sub(1)?;
    let line = source.lines().nth(line_index)?;
    let prefix: String = line.chars().take(body.col.checked_sub(1)?).collect();
    let col = prefix.encode_utf16().count();
    let new_text = if prefix.trim().is_empty() {
        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        format!("requires: {clause};{newline}{prefix}")
    } else {
        format!("requires: {clause}; ")
    };
    Some(json!({ "range": lsp_range(line_index, col, line_index, col), "newText": new_text }))
}

fn push_atom_code_lenses(
    source: &str,
    uri: &str,
    atom: &parser::Atom,
    lenses: &mut Vec<serde_json::Value>,
) {
    let drift = calculate_intent_drift(atom);
    lenses.push(serde_json::json!({
        "range": atom_name_range(source, atom),
        "command": {
            "title": format!("Intent Drift: {:.2}", drift),
            "command": "mumei.showIntentDrift",
            "arguments": [uri, atom.name.clone(), drift]
        },
        "data": {
            "kind": "intentDrift",
            "atom": atom.name,
            "score": drift
        }
    }));

    for clause in ["requires", "ensures"] {
        if let Some(range) = contract_clause_range(source, atom, clause) {
            lenses.push(serde_json::json!({
                "range": range,
                "command": {
                    "title": format!("Spec-Code Mapping: {} → {}", clause, atom.name),
                    "command": "mumei.showSpecCodeMapping",
                    "arguments": [uri, atom.name.clone(), clause]
                },
                "data": {
                    "kind": "specCodeMapping",
                    "atom": atom.name,
                    "clause": clause
                }
            }));
        }
    }
}

fn calculate_intent_drift(atom: &parser::Atom) -> f64 {
    let contract_complexity = constraint_complexity(&atom.requires)
        + constraint_complexity(&atom.ensures)
        + atom.forall_constraints.len() * 3;
    let implementation_complexity = expression_complexity(&atom.body_expr)
        + atom.effects.len() * 2
        + atom.resources.len()
        + atom.effect_pre.len()
        + atom.effect_post.len();
    let interface_complexity = atom.params.len() + atom.type_params.len() + atom.where_bounds.len();
    let total = contract_complexity + implementation_complexity + interface_complexity;

    (total as f64 / 32.0).min(1.0)
}

fn constraint_complexity(expr: &str) -> usize {
    let trimmed = expr.trim();
    if trimmed.is_empty() || trimmed == "true" {
        return 0;
    }

    let logical_ops = ["&&", "||", "=>", "forall", "exists"]
        .iter()
        .map(|op| trimmed.matches(op).count())
        .sum::<usize>();
    let comparisons = ["==", "!=", ">=", "<=", ">", "<"]
        .iter()
        .map(|op| trimmed.matches(op).count())
        .sum::<usize>();
    let arithmetic = ['+', '-', '*', '/', '%']
        .iter()
        .map(|op| trimmed.matches(*op).count())
        .sum::<usize>();
    let grouping = trimmed.matches('(').count() + trimmed.matches('[').count();

    1 + logical_ops * 2 + comparisons + arithmetic + grouping
}

fn expression_complexity(expr: &str) -> usize {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return 0;
    }

    let control_flow = ["if", "match", "while", "call", "perform", "acquire"]
        .iter()
        .map(|keyword| trimmed.matches(keyword).count())
        .sum::<usize>();
    let operators = ["&&", "||", "==", "!=", ">=", "<=", "+", "-", "*", "/", "%"]
        .iter()
        .map(|op| trimmed.matches(op).count())
        .sum::<usize>();

    1 + control_flow * 2 + operators
}

fn atom_name_range(source: &str, atom: &parser::Atom) -> serde_json::Value {
    let start_line = atom.span.line.saturating_sub(1);
    let lines: Vec<&str> = source.lines().collect();
    for (line_idx, line) in lines.iter().enumerate().skip(start_line) {
        if let Some(name_col) = line.find(&atom.name) {
            if line[..name_col].contains("atom") {
                return lsp_range(line_idx, name_col, line_idx, name_col + atom.name.len());
            }
        }
        if line_idx > start_line && is_item_start(line) {
            break;
        }
    }

    let start_col = atom.span.col.saturating_sub(1);
    lsp_range(
        start_line,
        start_col,
        start_line,
        start_col + atom.name.len(),
    )
}

fn contract_clause_range(
    source: &str,
    atom: &parser::Atom,
    clause: &str,
) -> Option<serde_json::Value> {
    let start_line = atom.span.line.saturating_sub(1);
    let lines: Vec<&str> = source.lines().collect();
    let needle = format!("{}:", clause);

    for (line_idx, line) in lines.iter().enumerate().skip(start_line) {
        if let Some(start_col) = line.find(&needle) {
            return Some(lsp_range(
                line_idx,
                start_col,
                line_idx,
                start_col + needle.len(),
            ));
        }
        if line_idx > start_line && is_item_start(line) {
            break;
        }
    }

    None
}

fn lsp_range(
    start_line: usize,
    start_character: usize,
    end_line: usize,
    end_character: usize,
) -> serde_json::Value {
    serde_json::json!({
        "start": { "line": start_line, "character": start_character },
        "end": { "line": end_line, "character": end_character }
    })
}

fn is_item_start(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("atom ")
        || trimmed.starts_with("async atom ")
        || trimmed.starts_with("trusted atom ")
        || trimmed.starts_with("unverified atom ")
        || trimmed.starts_with("struct ")
        || trimmed.starts_with("enum ")
        || trimmed.starts_with("trait ")
        || trimmed.starts_with("impl ")
        || trimmed.starts_with("effect ")
        || trimmed.starts_with("resource ")
        || trimmed.starts_with("extern ")
        || trimmed.starts_with("import ")
}

/// Report the Lean escalation state a sibling proof certificate records for
/// every atom in the file: `lean_verified` atoms the bridge already closed, and
/// `escalation_candidate` atoms still waiting on mumei-lean. The in-process
/// verification above stops at the first failing atom, so without the
/// certificate the editor would show at most one pending escalation per file.
/// `live_pending_atom` is the atom that failure already reported, which is
/// skipped here so it is not shown twice. `live_settled` are the atoms the
/// in-process run proved *and* classified as not needing mumei-lean; their
/// certificate entries are stale and skipped. A live `unsat` alone is not
/// enough: an atom outside the decidable fragment or marked `trusted` still
/// escalates after Z3 proves it, so its pending entry stays visible.
fn append_certificate_lean_escalation_diagnostics(
    path: &Path,
    source: &str,
    items: &[parser::Item],
    live_pending_atom: Option<&str>,
    live_settled: &BTreeSet<String>,
    diagnostics: &mut Vec<serde_json::Value>,
) {
    let cert_path = path.with_extension("proof.json");
    if !cert_path.exists() {
        return;
    }
    let Ok(cert) = proof_cert::load_certificate(&cert_path) else {
        return;
    };

    // Certificates record impl methods qualified as `Struct::method`, so the
    // lookup key is qualified the same way the verification path does it.
    let mut atoms: Vec<(String, &parser::Atom)> = Vec::new();
    for item in items {
        match item {
            parser::Item::Atom(atom) => atoms.push((atom.name.clone(), atom)),
            parser::Item::ImplBlock(impl_block) => atoms.extend(
                impl_block
                    .methods
                    .iter()
                    .map(|m| (format!("{}::{}", impl_block.struct_name, m.name), m)),
            ),
            _ => {}
        }
    }

    for atom_cert in &cert.atoms {
        let Some((name, atom)) = atoms.iter().find(|(name, _)| name == &atom_cert.name) else {
            continue;
        };
        // The certificate describes the source at generation time; an entry
        // whose atom has since been edited says nothing about the buffer. The
        // hash is computed the way the certifying run did: for the
        // certificate's own version, over the qualified atom.
        let mut qualified = (*atom).clone();
        qualified.name = name.clone();
        let current_hash =
            proof_cert::compute_atom_content_hash_for_version(&cert.version, &qualified);
        if current_hash.as_deref() != Some(atom_cert.content_hash.as_str()) {
            continue;
        }
        if atom_cert.z3_check_result != "lean_verified" && live_settled.contains(&atom_cert.name) {
            continue;
        }
        // Kernel-axiom audit failures are distinct from stale translator
        // metadata and pending escalations, so check the audit first.
        match proof_cert::lean_axiom_audit(atom_cert) {
            proof_cert::LeanAxiomAudit::Rejected { disallowed } => {
                diagnostics.push(serde_json::json!({
                    "range": atom_name_range(source, atom),
                    "severity": 2,
                    "source": "mumei-lean",
                    "message": format!(
                        "Lean escalation: axiom_rejected (disallowed kernel axioms: {:?}; certificate {})",
                        disallowed,
                        cert_path.display()
                    ),
                    "data": {
                        "lean_escalation": {
                            "status": "axiom_rejected",
                            "atom": atom_cert.name,
                            "z3_result_class": atom_cert.z3_result_class,
                            "certificate": cert_path.to_string_lossy(),
                            "disallowed": disallowed,
                        }
                    }
                }));
                continue;
            }
            proof_cert::LeanAxiomAudit::Error => {
                diagnostics.push(serde_json::json!({
                    "range": atom_name_range(source, atom),
                    "severity": 2,
                    "source": "mumei-lean",
                    "message": format!(
                        "Lean escalation: axiom_rejected (kernel axiom audit errored; certificate {})",
                        cert_path.display()
                    ),
                    "data": {
                        "lean_escalation": {
                            "status": "axiom_rejected",
                            "atom": atom_cert.name,
                            "z3_result_class": atom_cert.z3_result_class,
                            "certificate": cert_path.to_string_lossy(),
                        }
                    }
                }));
                continue;
            }
            proof_cert::LeanAxiomAudit::Passed { .. } | proof_cert::LeanAxiomAudit::Unaudited => {}
        }
        // Same membership rule as the escalation bundle: an atom is pending
        // while it carries an escalation reason and Lean has not closed it.
        if atom_cert.z3_check_result != "lean_verified" {
            let Some(reason) = atom_cert.escalation_reason.as_ref() else {
                continue;
            };
            if live_settled.contains(&atom_cert.name)
                || live_pending_atom == Some(atom_cert.name.as_str())
            {
                continue;
            }
            let reason = reason.as_str();
            // `skipped`: the certifying run never got a Z3 verdict for the atom.
            let check = atom_cert.z3_check_result.as_str();
            let severity =
                if crate::commands::verify::is_solver_inconclusive(check) || check == "skipped" {
                    2
                } else {
                    1
                };
            diagnostics.push(serde_json::json!({
                "range": atom_name_range(source, atom),
                "severity": severity,
                "source": "mumei-z3",
                "message": format!(
                    "Lean escalation: pending (z3 {}, reason {}; certificate {})",
                    atom_cert.z3_result_class,
                    reason,
                    cert_path.display()
                ),
                "data": {
                    "lean_escalation": {
                        "status": "pending",
                        "atom": atom_cert.name,
                        "z3_result_class": atom_cert.z3_result_class,
                        "escalation_reason": reason,
                        "certificate": cert_path.to_string_lossy(),
                    }
                }
            }));
            continue;
        }
        // Same acceptance rule as `verify_certificate`: a `lean_verified`
        // entry counts only when its Lean result metadata is current;
        // otherwise it is `stale_translator` and must not read as proven.
        if !proof_cert::lean_certificate_metadata_is_current(atom_cert) {
            diagnostics.push(serde_json::json!({
                "range": atom_name_range(source, atom),
                "severity": 2,
                "source": "mumei-lean",
                "message": format!(
                    "Lean escalation: stale_translator (certificate {} records lean_verified without current Lean result metadata; re-run mumei-lean)",
                    cert_path.display()
                ),
                "data": {
                    "lean_escalation": {
                        "status": "stale_translator",
                        "atom": atom_cert.name,
                        "z3_result_class": atom_cert.z3_result_class,
                        "certificate": cert_path.to_string_lossy(),
                    }
                }
            }));
            continue;
        }
        diagnostics.push(serde_json::json!({
            "range": atom_name_range(source, atom),
            "severity": 3,
            "source": "mumei-lean",
            "message": format!(
                "Lean escalation: lean_verified by mumei-lean (certificate {})",
                cert_path.display()
            ),
            "data": {
                "lean_escalation": {
                    "status": "lean_verified",
                    "atom": atom_cert.name,
                    "z3_result_class": atom_cert.z3_result_class,
                    "certificate": cert_path.to_string_lossy(),
                }
            }
        }));
    }
}

fn append_intent_drift_diagnostics(
    source: &str,
    items: &[parser::Item],
    diagnostics: &mut Vec<serde_json::Value>,
) {
    for item in items {
        match item {
            parser::Item::Atom(atom) => push_intent_drift_diagnostic(source, atom, diagnostics),
            parser::Item::ImplBlock(impl_block) => {
                for method in &impl_block.methods {
                    push_intent_drift_diagnostic(source, method, diagnostics);
                }
            }
            _ => {}
        }
    }
}

fn push_intent_drift_diagnostic(
    source: &str,
    atom: &parser::Atom,
    diagnostics: &mut Vec<serde_json::Value>,
) {
    let drift = calculate_intent_drift(atom);
    if drift < 0.75 {
        return;
    }

    diagnostics.push(serde_json::json!({
        "range": atom_name_range(source, atom),
        "severity": 2,
        "source": "mumei-intent",
        "message": format!(
            "High intent drift score ({:.2}) for atom '{}'. Review spec-code mapping.",
            drift,
            atom.name
        ),
        "data": {
            "intentDrift": drift,
            "atom": atom.name
        }
    }));
}

// =============================================================================
// Completion (textDocument/completion)
// =============================================================================

/// All mumei keywords (from mumei-core/src/parser/lexer.rs read_identifier)
const MUMEI_KEYWORDS: &[&str] = &[
    "atom",
    "atom_ref",
    "task_group",
    "task",
    "max_unroll",
    "let",
    "if",
    "else",
    "while",
    "match",
    "fn",
    "struct",
    "enum",
    "trait",
    "impl",
    "import",
    "type",
    "where",
    "requires",
    "ensures",
    "body",
    "true",
    "false",
    "trusted",
    "unverified",
    "async",
    "await",
    "acquire",
    "resource",
    "effect",
    "extern",
    "consume",
    "invariant",
    "decreases",
    "effects",
    "resources",
    "for",
    "forall",
    "exists",
    "ref",
    "mut",
    "call",
    "perform",
    "law",
    "priority",
    "mode",
    "exclusive",
    "shared",
    "includes",
    "parent",
    "as",
    "contract",
    "chan",
    "send",
    "recv",
    "cancel",
];

/// Build a CompletionItem list from keywords + cached parsed items.
fn build_completion_list(
    parsed_items: &HashMap<String, Vec<parser::Item>>,
    _current_uri: &str,
) -> serde_json::Value {
    let mut items: Vec<serde_json::Value> = Vec::new();

    // 1) Keywords (kind = 14)
    for kw in MUMEI_KEYWORDS {
        items.push(serde_json::json!({
            "label": kw,
            "kind": 14
        }));
    }

    // 2) Names from parsed items across all open documents
    for doc_items in parsed_items.values() {
        for item in doc_items {
            match item {
                parser::Item::Atom(a) => {
                    let mut detail = format!(
                        "atom {}  requires: {}  ensures: {}",
                        a.name,
                        a.requires.trim(),
                        a.ensures.trim()
                    );
                    let clause_labels = format_clause_labels(a);
                    if !clause_labels.is_empty() {
                        detail.push_str(&format!("  {}", clause_labels.replace('\n', " ")));
                    }
                    items.push(serde_json::json!({
                        "label": a.name,
                        "kind": 3,
                        "detail": detail
                    }));
                }
                parser::Item::EffectDef(e) => {
                    items.push(serde_json::json!({
                        "label": e.name,
                        "kind": 8
                    }));
                }
                parser::Item::TypeDef(t) => {
                    items.push(serde_json::json!({
                        "label": t.name,
                        "kind": 7
                    }));
                }
                parser::Item::StructDef(s) => {
                    items.push(serde_json::json!({
                        "label": s.name,
                        "kind": 7
                    }));
                }
                parser::Item::EnumDef(e) => {
                    items.push(serde_json::json!({
                        "label": e.name,
                        "kind": 7
                    }));
                }
                parser::Item::TraitDef(t) => {
                    items.push(serde_json::json!({
                        "label": t.name,
                        "kind": 8
                    }));
                }
                parser::Item::ResourceDef(r) => {
                    items.push(serde_json::json!({
                        "label": r.name,
                        "kind": 7
                    }));
                }
                _ => {}
            }
        }
    }

    serde_json::json!(items)
}

// =============================================================================
// Definition (textDocument/definition)
// =============================================================================

/// Extract the identifier word at a given (0-indexed) line and character position.
fn extract_word_at(source: &str, line: usize, character: usize) -> String {
    let target_line = match source.lines().nth(line) {
        Some(l) => l,
        None => return String::new(),
    };
    let chars: Vec<char> = target_line.chars().collect();
    // LSP `character` is a UTF-16 offset, not a char index — convert it
    // so positions after astral-plane characters don't drift.
    let character = match utf16_col_to_char_idx(target_line, character) {
        Some(idx) => idx,
        None => return String::new(),
    };
    if character >= chars.len() {
        return String::new();
    }
    // Only extract a word if the cursor is on an identifier character
    if !chars[character].is_alphanumeric() && chars[character] != '_' {
        return String::new();
    }
    // Scan backward to find word start
    let mut start = character;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    // Scan forward to find word end
    let mut end = character;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    if start == end {
        return String::new();
    }
    chars[start..end].iter().collect()
}

/// Search all cached parsed items for a definition matching the given name.
/// Returns a Location JSON value or Null if not found.
fn find_definition(
    parsed_items: &HashMap<String, Vec<parser::Item>>,
    name: &str,
) -> serde_json::Value {
    for (uri, doc_items) in parsed_items {
        for item in doc_items {
            let (item_name, span) = match item {
                parser::Item::Atom(a) => (&a.name, &a.span),
                parser::Item::TypeDef(t) => (&t.name, &t.span),
                parser::Item::StructDef(s) => (&s.name, &s.span),
                parser::Item::EnumDef(e) => (&e.name, &e.span),
                parser::Item::EffectDef(e) => (&e.name, &e.span),
                parser::Item::TraitDef(t) => (&t.name, &t.span),
                parser::Item::ResourceDef(r) => (&r.name, &r.span),
                _ => continue,
            };
            if item_name == name {
                // Span is 1-indexed; LSP expects 0-indexed
                let def_line = span.line.saturating_sub(1);
                let def_col = span.col.saturating_sub(1);
                // Use the span's file if it has a path, otherwise use the document URI
                let def_uri = if !span.file.is_empty() {
                    format!("file://{}", span.file)
                } else {
                    uri.clone()
                };
                return serde_json::json!({
                    "uri": def_uri,
                    "range": {
                        "start": { "line": def_line, "character": def_col },
                        "end": { "line": def_line, "character": def_col + span.len }
                    }
                });
            }
        }
    }
    serde_json::Value::Null
}

// =============================================================================
// LSP JSON-RPC I/O
// =============================================================================
/// LSP メッセージを stdin から読み取る（Content-Length ヘッダ付き）
fn read_message(reader: &mut impl BufRead) -> Result<String, String> {
    // ヘッダを読み取り
    let mut content_length: usize = 0;
    loop {
        let mut header_line = String::new();
        reader
            .read_line(&mut header_line)
            .map_err(|e| format!("Failed to read header: {}", e))?;
        let trimmed = header_line.trim();
        if trimmed.is_empty() {
            break; // ヘッダ終了（空行）
        }
        if let Some(len_str) = trimmed.strip_prefix("Content-Length: ") {
            content_length = len_str
                .parse::<usize>()
                .map_err(|e| format!("Invalid Content-Length: {}", e))?;
            // A malicious or corrupt peer can claim a multi-GB length and
            // make the server allocate it blindly.
            const MAX_LSP_MESSAGE_BYTES: usize = 64 * 1024 * 1024;
            if content_length > MAX_LSP_MESSAGE_BYTES {
                return Err(format!(
                    "Content-Length {} exceeds limit of {} bytes",
                    content_length, MAX_LSP_MESSAGE_BYTES
                ));
            }
        }
        // Content-Type 等は無視
    }
    if content_length == 0 {
        return Err("Content-Length is 0 or missing".to_string());
    }
    // ボディを読み取り
    let mut body = vec![0u8; content_length];
    reader
        .read_exact(&mut body)
        .map_err(|e| format!("Failed to read body: {}", e))?;
    String::from_utf8(body).map_err(|e| format!("Invalid UTF-8 in body: {}", e))
}
/// JSON-RPC レスポンスを送信
fn send_response(writer: &mut impl Write, id: serde_json::Value, result: serde_json::Value) {
    let response = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    });
    send_message(writer, &response);
}
/// JSON-RPC エラーレスポンスを送信
fn send_error(writer: &mut impl Write, id: serde_json::Value, code: i32, message: &str) {
    let response = serde_json::json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    });
    send_message(writer, &response);
}
/// textDocument/publishDiagnostics 通知を送信
fn send_diagnostics(writer: &mut impl Write, uri: &str, diagnostics: &[serde_json::Value]) {
    let notification = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {
            "uri": uri,
            "diagnostics": diagnostics
        }
    });
    send_message(writer, &notification);
}
/// LSP メッセージを stdout に送信（Content-Length ヘッダ付き）
fn send_message(writer: &mut impl Write, message: &serde_json::Value) {
    let body = serde_json::to_string(message).unwrap_or_default();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let _ = writer.write_all(header.as_bytes());
    let _ = writer.write_all(body.as_bytes());
    let _ = writer.flush();
}

// =============================================================================
// Tests
// =============================================================================
#[cfg(test)]
mod tests {
    use super::*;

    fn diagnose(uri: &str, source: &str) -> Vec<Value> {
        super::diagnose(uri, source, &mut DocumentVerification::default())
    }

    fn build_hover(source: &str, line: usize) -> Option<String> {
        super::build_hover(source, line, 0, None)
    }

    fn build_code_lenses(source: &str, uri: &str) -> Value {
        super::build_code_lenses(source, uri, None)
    }

    #[test]
    fn lsp_solver_failures_are_classified_as_inconclusive_even_with_reported_models() {
        let atom = parser::parse_atom("atom f(x: i64) body: x;");
        let error =
            verification::MumeiError::verification_at("solver had no verdict", atom.span.clone());
        for (solver_result, outcome) in [
            ("unknown", OutcomeClass::Unknown),
            ("timeout", OutcomeClass::Timeout),
            ("resource_limit", OutcomeClass::ResourceLimit),
        ] {
            let report = json!({
                "status": "failed",
                "failure_type": "postcondition_violated",
                "counterexample": { "x": 0 },
            });
            let feedback = lsp_failure_feedback(&atom, &error, Some(&report), solver_result);
            assert_eq!(feedback.outcome_class, outcome);
            assert_eq!(feedback.error_type, None);
            assert!(!feedback.feedback_instruction.contains("ensures"));
            assert!(feedback
                .failure_triage
                .unwrap()
                .repair_candidates
                .is_empty());
        }
        let unsupported = verification::MumeiError::verification_at(
            verification::UNVERIFIABLE_ERROR_PREFIX,
            atom.span.clone(),
        );
        let feedback = lsp_failure_feedback(&atom, &unsupported, None, "skipped");
        assert_eq!(feedback.outcome_class, OutcomeClass::UnsupportedFragment);
    }

    #[test]
    fn lsp_does_not_report_generic_atoms_as_verified() {
        let source = "atom id<T>(x: T) -> T body: x;\natom concrete(x: i64) -> i64 body: x;";
        let live = verify_source_for_lsp(Path::new("/test.mm"), source);
        assert!(live.failure.is_none());
        assert!(!live.settled.contains("id"));
        assert!(live.settled.contains("concrete"));
        let cache = DocumentVerification {
            atoms: live.atoms,
            ..Default::default()
        };
        let hover = super::build_hover(source, 0, 0, Some(&cache)).unwrap();
        assert!(!hover.contains("**Verification:**"));
        let lenses = super::build_code_lenses(source, "file:///test.mm", Some(&cache));
        let statuses: Vec<_> = lenses
            .as_array()
            .unwrap()
            .iter()
            .filter(|lens| lens["data"]["kind"] == "verificationStatus")
            .collect();
        assert_eq!(statuses.len(), 1);
        assert_eq!(statuses[0]["data"]["atom"], "concrete");
    }

    #[test]
    fn lsp_reports_pre_verification_errors_as_errors() {
        for (source, message) in [
            (
                "atom f(x: i64) -> i64 semantics: bitvector; body: x;",
                "unknown semantics mode",
            ),
            (
                "atom f(x: [[i64]]) -> i64 body: 0;",
                "uses a nested array type",
            ),
        ] {
            let diagnostics = diagnose("file:///test.mm", source);
            let diagnostic = diagnostics
                .iter()
                .find(|diag| diag["message"].as_str().unwrap().contains(message))
                .unwrap_or_else(|| panic!("missing {message:?} diagnostic: {diagnostics:?}"));
            assert_eq!(diagnostic["severity"], 1);
            assert_eq!(
                diagnostic["data"]["verification_status"]["inconclusive"],
                false
            );
            assert_eq!(
                diagnostic["data"]["failure_triage"]["outcome_class"],
                "encoding_error"
            );
            assert!(diagnostic["data"].get("lean_escalation").is_none());
        }
    }

    #[test]
    fn lsp_hover_selects_same_line_atom_by_utf16_column() {
        let source = "  atom first() requires \"😀\": true; body: 1; atom second() body: 2;";
        let column = |name| source[..source.find(name).unwrap()].encode_utf16().count();
        for (character, atom) in [
            (0, "first"),
            (column("first"), "first"),
            (column("atom second"), "second"),
            (column("second"), "second"),
        ] {
            let hover = super::build_hover(source, 0, character, None).unwrap();
            assert!(hover.starts_with(&format!("### atom {atom}\n")));
        }
        assert!(super::build_hover(source, 1, 0, None).is_none());
    }

    #[test]
    fn lsp_requires_edit_preserves_existing_clauses_and_uses_utf16() {
        let source =
            "atom f(x: i64) requires \"😀 body:\": x >= 0; ensures: true; body: x; // comment";
        let items = parser::parse_module_checked(source).unwrap();
        let atom = document_atoms(&items).next().unwrap();
        let edit = requires_insertion(source, atom, "x != 0").unwrap();
        let offset = source.rfind("body:").unwrap();
        assert_eq!(
            edit["range"]["start"]["character"],
            source[..offset].encode_utf16().count()
        );
        let edited = format!(
            "{}{}{}",
            &source[..offset],
            edit["newText"].as_str().unwrap(),
            &source[offset..]
        );
        let items = parser::parse_module_checked(&edited).unwrap();
        let updated = document_atoms(&items).next().unwrap();
        assert_eq!(updated.requires, "(x >= 0) && (x != 0)");
        assert_eq!(updated.clause_labels, atom.clause_labels);
        assert_eq!(updated.body_expr, atom.body_expr);
    }

    #[test]
    fn test_build_code_lenses_for_atom_and_contract_clauses() {
        let source = r#"
atom inc(n: i64)
    requires: n >= 0;
    ensures: result == n + 1;
    body: n + 1;
"#;

        let result = build_code_lenses(source, "file:///test.mm");
        let lenses = result.as_array().expect("should be array");
        let titles: Vec<&str> = lenses
            .iter()
            .filter_map(|lens| {
                lens.pointer("/command/title")
                    .and_then(|title| title.as_str())
            })
            .collect();

        assert_eq!(lenses.len(), 3);
        assert!(titles
            .iter()
            .any(|title| title.starts_with("Intent Drift:")));
        assert!(titles.contains(&"Spec-Code Mapping: requires → inc"));
        assert!(titles.contains(&"Spec-Code Mapping: ensures → inc"));
    }

    #[test]
    fn test_calculate_intent_drift_increases_with_complexity() {
        let simple = parser::parse_atom(
            "atom simple(n: i64) requires: true; ensures: result == n; body: n;",
        );
        let complex = parser::parse_atom(
            "atom complex(a: i64, b: i64) requires: a >= 0 && b >= 0 && a != b; ensures: result >= a && result >= b && result == a + b; effects: [IO]; body: if a > b { a + b } else { b + a };",
        );

        assert!(calculate_intent_drift(&complex) > calculate_intent_drift(&simple));
    }

    #[test]
    fn test_completion_includes_keywords() {
        let parsed_items: HashMap<String, Vec<parser::Item>> = HashMap::new();
        let result = build_completion_list(&parsed_items, "file:///test.mm");
        let items = result.as_array().expect("should be array");
        let labels: Vec<&str> = items
            .iter()
            .filter_map(|i| i.get("label").and_then(|l| l.as_str()))
            .collect();
        assert!(labels.contains(&"atom"));
        assert!(labels.contains(&"requires"));
        assert!(labels.contains(&"ensures"));
        assert!(labels.contains(&"effect"));
        assert!(labels.contains(&"struct"));
        assert!(labels.contains(&"import"));
        // Check keyword kind = 14
        let atom_item = items
            .iter()
            .find(|i| i.get("label").and_then(|l| l.as_str()) == Some("atom"))
            .unwrap();
        assert_eq!(atom_item.get("kind").and_then(|k| k.as_u64()), Some(14));
    }

    #[test]
    fn test_hover_includes_clause_labels() {
        let source = r#"atom safe(x: i64) -> i64
requires "positive \"input\"": x > 0;
ensures "nonzero result": result != 0;
body: x;
"#;
        let hover = build_hover(source, 0).expect("hover for atom declaration");
        assert!(hover.contains("requires \"positive \\\"input\\\"\": x > 0;"));
        assert!(hover.contains("ensures \"nonzero result\": result != 0;"));
    }

    #[test]
    fn test_completion_includes_atoms_from_cache() {
        let mut parsed_items: HashMap<String, Vec<parser::Item>> = HashMap::new();
        let source = r#"atom inc(n: i64)
requires "nonnegative input": n >= 0;
ensures "increments input": result == n + 1;
body: n + 1;
"#;
        let items = parser::parse_module(source);
        assert!(!items.is_empty(), "should parse at least one item");
        parsed_items.insert("file:///test.mm".to_string(), items);

        let result = build_completion_list(&parsed_items, "file:///test.mm");
        let completion_items = result.as_array().expect("should be array");
        let labels: Vec<&str> = completion_items
            .iter()
            .filter_map(|i| i.get("label").and_then(|l| l.as_str()))
            .collect();
        assert!(labels.contains(&"inc"), "should contain atom name 'inc'");
        // Atom kind = 3 (Function)
        let inc_item = completion_items
            .iter()
            .find(|i| i.get("label").and_then(|l| l.as_str()) == Some("inc"))
            .unwrap();
        assert_eq!(inc_item.get("kind").and_then(|k| k.as_u64()), Some(3));
        let detail = inc_item
            .get("detail")
            .and_then(|value| value.as_str())
            .expect("atom completion detail");
        assert!(detail.contains("requires \"nonnegative input\": n >= 0;"));
        assert!(detail.contains("ensures \"increments input\": result == n + 1;"));
    }

    #[test]
    fn test_error_mentions_atom_uses_identifier_boundaries() {
        assert!(error_mentions_atom("Verification failed for 'add'", "add"));
        assert!(!error_mentions_atom(
            "Verification failed for 'safe_add'",
            "add"
        ));
        assert!(!error_mentions_atom(
            "Verification failed for 'adder'",
            "add"
        ));
    }

    #[test]
    fn test_extract_word_at_basic() {
        let source = "atom inc(n: i64)";
        assert_eq!(extract_word_at(source, 0, 0), "atom");
        assert_eq!(extract_word_at(source, 0, 5), "inc");
        assert_eq!(extract_word_at(source, 0, 9), "n");
    }

    #[test]
    fn test_extract_word_at_non_identifier() {
        let source = "atom inc(n: i64)";
        // Position 8 is '(' — should return empty, not "inc"
        assert_eq!(extract_word_at(source, 0, 8), "");
        // Position 4 is ' ' — should return empty, not "atom"
        assert_eq!(extract_word_at(source, 0, 4), "");
        // Position 11 is ':' — should return empty, not "n"
        assert_eq!(extract_word_at(source, 0, 11), "");
    }

    #[test]
    fn test_extract_word_at_out_of_bounds() {
        let source = "hello";
        assert_eq!(extract_word_at(source, 1, 0), "");
        assert_eq!(extract_word_at(source, 0, 100), "");
    }

    #[test]
    fn test_find_definition_atom() {
        let mut parsed_items: HashMap<String, Vec<parser::Item>> = HashMap::new();
        let source = "atom inc(n: i64) requires: n >= 0; ensures: result == n + 1; body: n + 1;";
        let items = parser::parse_module(source);
        parsed_items.insert("file:///test.mm".to_string(), items);

        let result = find_definition(&parsed_items, "inc");
        assert!(!result.is_null(), "should find definition for 'inc'");
        assert!(result.get("uri").is_some());
        assert!(result.get("range").is_some());
    }

    #[test]
    fn test_find_definition_not_found() {
        let parsed_items: HashMap<String, Vec<parser::Item>> = HashMap::new();
        let result = find_definition(&parsed_items, "nonexistent");
        assert!(result.is_null());
    }

    #[test]
    fn test_keyword_list_completeness() {
        // Verify MUMEI_KEYWORDS matches the lexer's keyword count (56)
        assert_eq!(
            MUMEI_KEYWORDS.len(),
            56,
            "MUMEI_KEYWORDS count should match lexer keywords, got {}",
            MUMEI_KEYWORDS.len()
        );
        // Verify no duplicates
        let mut seen = std::collections::HashSet::new();
        for kw in MUMEI_KEYWORDS {
            assert!(seen.insert(kw), "Duplicate keyword: {}", kw);
        }
    }

    #[test]
    fn test_diagnose_reports_top_level_junk_next_to_a_valid_atom() {
        let source = "atom id(x: i64) -> i64 { ensures: result == x; body: { x } }\nnot an item\n";
        let diagnostics = diagnose("untitled:junk.mm", source);
        let first = diagnostics.first().expect("a parse error");
        assert_eq!(first["severity"], 1);
        assert_eq!(first["range"]["start"]["line"], 1);
        assert_eq!(first["range"]["start"]["character"], 0);
        assert!(first["message"]
            .as_str()
            .unwrap()
            .starts_with("Parse error: unexpected token not at top level at 2:1"));
    }

    #[test]
    fn test_parse_error_ranges_use_utf16_and_the_parser_location() {
        // `x` is char 4 but UTF-16 unit 5: the emoji is a surrogate pair.
        let diagnostics = diagnose("untitled:emoji.mm", "\"\u{1F600}\" x\n");
        let x = diagnostics
            .iter()
            .find(|d| {
                d["message"]
                    .as_str()
                    .unwrap()
                    .contains("token x at top level")
            })
            .expect("a diagnostic for `x`");
        assert_eq!(x["range"]["start"]["line"], 0);
        assert_eq!(x["range"]["start"]["character"], 5);
        assert_eq!(x["range"]["end"]["character"], 6);

        let quoted = diagnose("untitled:quoted.mm", "\n\"oops at top level at 5:6\"\n");
        assert_eq!(quoted[0]["range"]["start"]["line"], 1, "{quoted:?}");
        assert_eq!(quoted[0]["range"]["start"]["character"], 0);
    }

    #[test]
    fn test_intent_drift_survives_a_syntax_error_elsewhere() {
        let atom = "atom complex(a: i64, b: i64) requires: a >= 0 && b >= 0 && a != b && a < 100 && b < 100; ensures: result >= a && result >= b && result == a + b && result < 200; effects: [IO]; body: { if a > b { if a > 50 { a + b } else { b + a } } else { if b > 50 { b + a } else { a + b } } };\n";
        let drift = |diagnostics: &[serde_json::Value]| {
            diagnostics
                .iter()
                .filter(|d| d["source"] == "mumei-intent")
                .count()
        };
        let clean = drift(&diagnose("untitled:clean.mm", atom));
        assert!(clean > 0, "fixture should trigger intent drift");
        let broken = diagnose("untitled:broken.mm", &format!("{atom}not an item\n"));
        assert!(broken.iter().any(|d| d["severity"] == 1));
        assert_eq!(drift(&broken), clean, "{broken:?}");
    }

    #[test]
    fn test_diagnose_accepts_well_formed_and_comment_only_sources() {
        let atom = "atom id(x: i64) -> i64 { ensures: result == x; body: { x } };\n";
        assert!(diagnose("untitled:ok.mm", atom).is_empty());
        assert!(diagnose("untitled:empty.mm", "// nothing yet\n").is_empty());
    }

    #[test]
    fn test_top_level_failure_position_ignores_nested_locations() {
        assert_eq!(
            top_level_failure_position("unexpected token } at top level at 3:12; expected"),
            Some((2, 11))
        );
        assert_eq!(
            top_level_failure_position(
                "unexpected token \"a at top level at 9:9\" at top level at 2:3; expected"
            ),
            Some((1, 2))
        );
        assert_eq!(
            top_level_failure_position(
                "while loop requires an 'invariant' clause, found { at 1:26"
            ),
            None
        );
    }
}
