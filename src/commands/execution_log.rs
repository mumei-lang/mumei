//! `mumei execution-log` — inspect the Phase A append-only execution log
//! (issue #1556). Chain semantics and the witnessless limit live in
//! `mumei_core::execution_log`.

use crate::cli::ExecutionLogCommand;
use mumei_core::execution_log as xlog;
use std::path::PathBuf;

pub(crate) fn cmd_execution_log(command: ExecutionLogCommand) {
    match command {
        ExecutionLogCommand::VerifyChain { log, json } => {
            let log_path = log
                .map(PathBuf::from)
                .unwrap_or_else(|| xlog::execution_log_path(std::path::Path::new(".")));
            if !log_path.exists() {
                eprintln!(
                    "error: execution log not found: {} (no executions recorded here yet?)",
                    log_path.display()
                );
                std::process::exit(4);
            }
            match xlog::verify_chain(&log_path) {
                Ok(report) => {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&report).expect("report serializes")
                        );
                    } else {
                        println!(
                            "execution log chain: {} entries, {}",
                            report.entry_count,
                            if report.chain_valid {
                                "valid"
                            } else {
                                "INVALID (tampering or corruption detected)"
                            }
                        );
                        if let Some(head) = &report.head_digest {
                            println!("  head chain digest: {head}");
                        }
                        for entry in report
                            .entries
                            .iter()
                            .filter(|e| !e.digest_valid || !e.link_valid)
                        {
                            println!(
                                "  entry {}: {} digest {} link {}",
                                entry.position + 1,
                                &entry.chain_digest[..12.min(entry.chain_digest.len())],
                                if entry.digest_valid { "ok" } else { "MISMATCH" },
                                if entry.link_valid { "ok" } else { "BROKEN" },
                            );
                        }
                        if report.time_monotonicity_valid {
                            println!("  declared times: consistent with chain order");
                        } else {
                            println!(
                                "  declared times: INCONSISTENT ({} inversion(s), {} unparseable)",
                                report.time_inversions, report.time_unparseable
                            );
                        }
                        println!("  limit: {}", report.witnessless_limit);
                    }
                    if !report.chain_valid {
                        std::process::exit(1);
                    }
                }
                Err(error) => {
                    eprintln!("execution log chain verification failed: {error}");
                    std::process::exit(2);
                }
            }
        }
    }
}
