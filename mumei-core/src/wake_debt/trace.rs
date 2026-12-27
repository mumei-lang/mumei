//! Per-invocation accounting of the runtime's `MUMEI_WAIT_TRACE` lines.

use super::{account_wait, LockOrder, WaitEvent, WaitPoint, WaitReport, WaitScope, WakeSource};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const WAIT_TRACE_SCHEMA: &str = "mumei.wait-trace/v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Line {
    schema: String,
    pid: i64,
    invocation: u64,
    seq: u64,
    wait_point: String,
    target: i64,
    event: String,
    source: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct TracedWait {
    pub pid: i64,
    pub invocation: u64,
    pub target: i64,
    pub report: WaitReport,
}

#[derive(Debug, PartialEq, Eq)]
pub struct TraceError {
    /// One-based line of the trace.
    pub line: usize,
    pub reason: &'static str,
}

impl std::fmt::Display for TraceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "wait trace line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for TraceError {}

struct Invocation {
    wait_point: WaitPoint,
    target: i64,
    events: Vec<WaitEvent>,
    last_line: usize,
    next_seq: u64,
}

/// Account for every invocation in a trace, ordered by `(pid, invocation)`.
///
/// The whole trace is rejected if any line is malformed or an invocation's
/// history has a gap. An invocation without an `exited` line is reported as
/// far as it was observed: blocked means outstanding debt, which by itself
/// shows neither a deadlock nor that a wake will never arrive.
///
/// The runtime cannot see the caller's `acquire` sections or the static
/// lock-order result, so reports say `scope_unobserved` and `not_checked`.
pub fn reconcile_trace(trace: &str) -> Result<Vec<TracedWait>, TraceError> {
    let mut invocations = BTreeMap::<(i64, u64), Invocation>::new();
    for (index, text) in trace.lines().enumerate() {
        let number = index + 1;
        let fail = |reason| TraceError {
            line: number,
            reason,
        };
        let line: Line = serde_json::from_str(text).map_err(|_| fail("malformed line"))?;
        if line.schema != WAIT_TRACE_SCHEMA {
            return Err(fail("unsupported schema"));
        }
        let wait_point = match line.wait_point.as_str() {
            "channel_recv" => WaitPoint::ChannelReceive,
            "channel_send" => WaitPoint::ChannelSend,
            "group_any" => WaitPoint::GroupAny,
            _ => return Err(fail("wait point is not emitted by the runtime")),
        };
        let event = match (line.event.as_str(), line.source.as_deref()) {
            ("entered", None) => None,
            ("blocked", None) => Some(WaitEvent::Blocked),
            ("rechecked_pending", None) => Some(WaitEvent::RecheckedPending),
            ("exited", Some(source)) => Some(WaitEvent::Exited(match source {
                "channel_filled" => WakeSource::ChannelFilled,
                "channel_drained" => WakeSource::ChannelDrained,
                "winner_published" => WakeSource::WinnerPublished,
                "cooperative_cancellation" => WakeSource::CooperativeCancellation,
                _ => return Err(fail("unknown exit source")),
            })),
            _ => return Err(fail("unknown event or misplaced source")),
        };
        let key = (line.pid, line.invocation);
        match event {
            None => {
                if line.seq != 0 {
                    return Err(fail("entry sequence is not zero"));
                }
                if invocations.contains_key(&key) {
                    return Err(fail("invocation entered more than once"));
                }
                invocations.insert(
                    key,
                    Invocation {
                        wait_point,
                        target: line.target,
                        events: Vec::new(),
                        last_line: number,
                        next_seq: 1,
                    },
                );
            }
            Some(event) => {
                let invocation = invocations
                    .get_mut(&key)
                    .ok_or_else(|| fail("event before entry"))?;
                if line.seq != invocation.next_seq {
                    return Err(fail("sequence gap or repeat"));
                }
                if wait_point != invocation.wait_point || line.target != invocation.target {
                    return Err(fail("wait point or target changed"));
                }
                invocation.next_seq += 1;
                invocation.last_line = number;
                // A recheck after a pending wait is always valid; skipping it
                // keeps long histories from being replayed on every line.
                let repeats = event == WaitEvent::RecheckedPending
                    && matches!(
                        invocation.events.last(),
                        Some(WaitEvent::Blocked | WaitEvent::RecheckedPending)
                    );
                invocation.events.push(event);
                // Checked per line so the error names the offending one.
                if !repeats {
                    account(invocation).map_err(fail)?;
                }
            }
        }
    }
    invocations
        .into_iter()
        .map(|((pid, id), invocation)| {
            let report = account(&invocation).map_err(|reason| TraceError {
                line: invocation.last_line,
                reason,
            })?;
            Ok(TracedWait {
                pid,
                invocation: id,
                target: invocation.target,
                report,
            })
        })
        .collect()
}

fn account(invocation: &Invocation) -> Result<WaitReport, &'static str> {
    account_wait(
        invocation.wait_point,
        WaitScope::Unobserved,
        LockOrder::NotChecked,
        &invocation.events,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wake_debt::{ReleaseLiveness, WakeDebt};

    fn line(invocation: u64, seq: u64, point: &str, event: &str) -> String {
        format!(
            r#"{{"schema":"{WAIT_TRACE_SCHEMA}","pid":7,"invocation":{invocation},"seq":{seq},"wait_point":"{point}","target":3,"event":{event}}}"#
        )
    }

    const ENTERED: &str = r#""entered""#;
    const BLOCKED: &str = r#""blocked""#;
    const RECHECKED: &str = r#""rechecked_pending""#;

    fn exited(source: &str) -> String {
        format!(r#""exited","source":"{source}""#)
    }

    #[test]
    fn interleaved_invocations_are_accounted_separately() {
        let trace = [
            line(1, 0, "channel_recv", ENTERED),
            line(2, 0, "channel_send", ENTERED),
            line(1, 1, "channel_recv", BLOCKED),
            line(2, 1, "channel_send", &exited("channel_drained")),
            line(3, 0, "group_any", ENTERED),
            line(1, 2, "channel_recv", RECHECKED),
            line(1, 3, "channel_recv", &exited("channel_filled")),
            line(4, 0, "group_any", ENTERED),
            line(4, 1, "group_any", BLOCKED),
        ]
        .join("\n");
        let waits = reconcile_trace(&trace).unwrap();
        let summary: Vec<_> = waits
            .iter()
            .map(|wait| {
                assert_eq!((wait.pid, wait.target), (7, 3));
                assert_eq!(
                    wait.report.release_liveness,
                    ReleaseLiveness::ScopeUnobserved
                );
                assert_eq!(wait.report.lock_order, LockOrder::NotChecked);
                (
                    wait.invocation,
                    wait.report.wake_debt,
                    wait.report.rechecked_pending,
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (1, WakeDebt::Discharged(WakeSource::ChannelFilled), 1),
                (2, WakeDebt::NotIncurred, 0),
                (3, WakeDebt::NotIncurred, 0),
                (4, WakeDebt::Outstanding, 0),
            ]
        );
        assert!(reconcile_trace("").unwrap().is_empty());
    }

    #[test]
    fn incomplete_or_inconsistent_histories_are_rejected() {
        let entered = line(1, 0, "channel_recv", ENTERED);
        let blocked = line(1, 1, "channel_recv", BLOCKED);
        let cases = [
            (vec![blocked.clone()], "event before entry"),
            (
                vec![line(1, 1, "channel_recv", ENTERED)],
                "entry sequence is not zero",
            ),
            (
                vec![entered.replace("\"seq\":0", "\"seq\":0,\"seq\":0")],
                "malformed line",
            ),
            (vec![entered.clone(), " ".to_string()], "malformed line"),
            (
                vec![entered.clone(), line(1, 2, "channel_recv", BLOCKED)],
                "sequence gap or repeat",
            ),
            (
                vec![entered.clone(), blocked.clone(), blocked.clone()],
                "sequence gap or repeat",
            ),
            (
                vec![entered.clone(), entered.clone()],
                "invocation entered more than once",
            ),
            (
                vec![entered.clone(), line(1, 1, "channel_send", BLOCKED)],
                "wait point or target changed",
            ),
            (
                vec![
                    entered.clone(),
                    blocked.replace("\"target\":3", "\"target\":4"),
                ],
                "wait point or target changed",
            ),
            (
                vec![
                    entered.clone(),
                    line(1, 1, "channel_recv", &exited("channel_drained")),
                ],
                "exit source does not apply to this wait point",
            ),
            (
                vec![entered.clone(), line(1, 1, "channel_recv", RECHECKED)],
                "event does not apply in this wait state",
            ),
            (
                vec![
                    entered.clone(),
                    line(1, 1, "channel_recv", &exited("channel_filled")),
                    line(1, 2, "channel_recv", BLOCKED),
                ],
                "event does not apply in this wait state",
            ),
            (
                vec![
                    entered.clone(),
                    line(1, 1, "channel_recv", &exited("timeout")),
                ],
                "unknown exit source",
            ),
            (
                vec![entered.clone(), line(1, 1, "channel_recv", r#""exited""#)],
                "unknown event or misplaced source",
            ),
            (
                vec![line(1, 0, "task_join", ENTERED)],
                "wait point is not emitted by the runtime",
            ),
            (vec![entered.replace("/v1", "/v2")], "unsupported schema"),
            (
                vec![entered.replace("\"pid\"", "\"payload\":1,\"pid\"")],
                "malformed line",
            ),
            (
                vec![entered.clone(), blocked[..20].to_string()],
                "malformed line",
            ),
        ];
        for (lines, reason) in cases {
            let error = reconcile_trace(&lines.join("\n")).unwrap_err();
            assert_eq!(
                (error.line, error.reason),
                (lines.len(), reason),
                "{lines:?}"
            );
        }
    }
}
