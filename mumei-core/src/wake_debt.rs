//! Conditional progress accounting for representative native wait points.

use serde::Serialize;

mod extern_blocking;
mod trace;

pub use extern_blocking::{classify_extern, ExternBlocking, ExternWaitContract};
pub use trace::{reconcile_trace, TraceError, TracedWait, WAIT_TRACE_SCHEMA};

pub const ENVIRONMENT_PREMISE_IDS: &[&str] = &[
    "concurrency.runtime-resources",
    "concurrency.waiter-scheduling",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitPoint {
    ChannelReceive,
    ChannelSend,
    GroupAny,
    TaskJoin,
    /// The mutex acquisition that enters an `acquire` section.
    ResourceLock,
    /// A foreign call listed by [`classify_extern`].
    ExternCall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeSource {
    ChannelFilled,
    ChannelDrained,
    WinnerPublished,
    CooperativeCancellation,
    ChildExited,
    ResourceUnlocked,
    ExternReturned,
}

#[derive(Debug, Serialize)]
pub struct WakeRule {
    pub source: WakeSource,
    pub notification: &'static str,
    pub finite_progress_condition: &'static str,
}

const CHANNEL_CANCEL: WakeRule = WakeRule {
    source: WakeSource::CooperativeCancellation,
    notification: "broadcast on initialized channel condition variables",
    finite_progress_condition: "Cancellation of the current group or an ancestor is published and its broadcast reaches the sleeping channel waiter in finite steps.",
};

const RECEIVE: &[WakeRule] = &[
    WakeRule {
        source: WakeSource::ChannelFilled,
        notification: "sender broadcasts on the channel condition variable",
        finite_progress_condition: "A sender fills the slot and notifies in finite steps, a value is still available on recheck, and the cancellation check does not take the cancellation path.",
    },
    CHANNEL_CANCEL,
];

const SEND: &[WakeRule] = &[
    WakeRule {
        source: WakeSource::ChannelDrained,
        notification: "receiver broadcasts on the channel condition variable",
        finite_progress_condition: "A receiver drains the slot and notifies in finite steps, the slot is still free on recheck, and the cancellation check does not take the cancellation path.",
    },
    CHANNEL_CANCEL,
];

const GROUP_ANY: &[WakeRule] = &[
    WakeRule {
        source: WakeSource::WinnerPublished,
        notification: "winner signals the group condition variable",
        finite_progress_condition: "A child publishes the winner and signals the group's waiting parent in finite steps.",
    },
    WakeRule {
        source: WakeSource::CooperativeCancellation,
        notification: "broadcast on initialized group condition variables",
        finite_progress_condition: "Cancellation of the group or an ancestor is published and its broadcast reaches the sleeping group waiter in finite steps.",
    },
];

const JOIN: &[WakeRule] = &[WakeRule {
    source: WakeSource::ChildExited,
    notification: "target thread exits; no cooperative cancellation broadcast to join",
    finite_progress_condition:
        "The target thread actually exits in finite steps and join returns successfully.",
}];

const RESOURCE_LOCK: &[WakeRule] = &[WakeRule {
    source: WakeSource::ResourceUnlocked,
    notification: "holder unlocks the named resource mutex; no cooperative cancellation wakeup",
    finite_progress_condition:
        "Every holder ahead of this waiter unlocks in finite steps and this waiter is given the mutex.",
}];

const EXTERN_CALL: &[WakeRule] = &[WakeRule {
    source: WakeSource::ExternReturned,
    notification: "foreign function returns; no cooperative cancellation wakeup",
    finite_progress_condition:
        "The return condition of the classified extern contract occurs in finite steps.",
}];

impl WaitPoint {
    /// Whether an intermediate wake with a false predicate can be observed.
    fn rechecks(self) -> bool {
        matches!(
            self,
            Self::ChannelReceive | Self::ChannelSend | Self::GroupAny
        )
    }

    fn rules(self) -> &'static [WakeRule] {
        match self {
            Self::ChannelReceive => RECEIVE,
            Self::ChannelSend => SEND,
            Self::GroupAny => GROUP_ANY,
            Self::TaskJoin => JOIN,
            Self::ResourceLock => RESOURCE_LOCK,
            Self::ExternCall => EXTERN_CALL,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitEvent {
    /// The predicate was false and this wait invocation had to block.
    Blocked,
    /// A wake returned control, but the exit predicate was still false.
    RecheckedPending,
    /// The invocation returned with this exit reason, not necessarily due to
    /// the corresponding notification (for example on a fast path).
    Exited(WakeSource),
    /// A test or caller's budget expired; no runtime progress follows from it.
    TimeoutElapsed,
    /// The enclosing acquire section's unlock was reached successfully.
    GuardReleased,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitScope {
    OutsideAcquire,
    InsideAcquire,
    /// The observer cannot tell whether a named guard is held.
    Unobserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeDebt {
    NotIncurred,
    Outstanding,
    Discharged(WakeSource),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LockOrder {
    NotChecked,
    Passed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseLiveness {
    OutsideAcquire,
    BlockedInsideAcquire,
    UnlockNotObserved,
    Released,
    ScopeUnobserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeoutGuarantee {
    NotGuaranteed,
}

#[derive(Debug, Serialize)]
pub struct WaitReport {
    pub wait_point: WaitPoint,
    pub wake_debt: WakeDebt,
    /// The supplied exit reason, even if the invocation never blocked.
    pub exit_source: Option<WakeSource>,
    pub lock_order: LockOrder,
    pub finite_progress_reasons: &'static [WakeRule],
    pub timeout_guarantee: TimeoutGuarantee,
    pub release_liveness: ReleaseLiveness,
    pub rechecked_pending: usize,
    pub environment_premise_ids: &'static [&'static str],
}

/// Account for one invocation from its entry, not for an entire schedule.
/// An incomplete prefix may end with outstanding debt. The rules are
/// conditional on their stated conditions and premises; neither the events
/// nor a passing lock-order check establish those conditions for other runs.
pub fn account_wait(
    wait_point: WaitPoint,
    scope: WaitScope,
    lock_order: LockOrder,
    events: &[WaitEvent],
) -> Result<WaitReport, &'static str> {
    let rules = wait_point.rules();
    let mut debt = WakeDebt::NotIncurred;
    let mut exit_source = None;
    let mut released = false;
    let mut rechecked_pending = 0;
    for &event in events {
        match event {
            WaitEvent::Blocked if exit_source.is_none() && debt == WakeDebt::NotIncurred => {
                debt = WakeDebt::Outstanding;
            }
            WaitEvent::RecheckedPending
                if wait_point.rechecks() && debt == WakeDebt::Outstanding =>
            {
                rechecked_pending += 1;
            }
            WaitEvent::Exited(source) if exit_source.is_none() => {
                if !rules.iter().any(|rule| rule.source == source) {
                    return Err("exit source does not apply to this wait point");
                }
                if debt == WakeDebt::Outstanding {
                    debt = WakeDebt::Discharged(source);
                }
                exit_source = Some(source);
            }
            // A budget is an observation, not a runtime wake or unlock.
            WaitEvent::TimeoutElapsed => {}
            WaitEvent::GuardReleased
                if scope == WaitScope::InsideAcquire && exit_source.is_some() && !released =>
            {
                released = true;
            }
            _ => return Err("event does not apply in this wait state"),
        }
    }

    let release_liveness = match (scope, released, debt) {
        (WaitScope::OutsideAcquire, _, _) => ReleaseLiveness::OutsideAcquire,
        (WaitScope::Unobserved, _, _) => ReleaseLiveness::ScopeUnobserved,
        (_, true, _) => ReleaseLiveness::Released,
        (_, _, WakeDebt::Outstanding) => ReleaseLiveness::BlockedInsideAcquire,
        _ => ReleaseLiveness::UnlockNotObserved,
    };
    Ok(WaitReport {
        wait_point,
        wake_debt: debt,
        exit_source,
        lock_order,
        finite_progress_reasons: rules,
        timeout_guarantee: TimeoutGuarantee::NotGuaranteed,
        release_liveness,
        rechecked_pending,
        environment_premise_ids: ENVIRONMENT_PREMISE_IDS,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use WaitEvent::{Blocked, Exited, GuardReleased, RecheckedPending, TimeoutElapsed};
    use WaitPoint::{ChannelReceive, ChannelSend, GroupAny, TaskJoin};
    use WaitScope::{InsideAcquire, OutsideAcquire};
    use WakeSource::{
        ChannelDrained, ChannelFilled, ChildExited, CooperativeCancellation, WinnerPublished,
    };

    #[test]
    fn each_wait_point_has_explicit_exit_sources_and_incomplete_prefixes() {
        for (point, sources) in [
            (
                ChannelReceive,
                &[ChannelFilled, CooperativeCancellation][..],
            ),
            (ChannelSend, &[ChannelDrained, CooperativeCancellation]),
            (GroupAny, &[WinnerPublished, CooperativeCancellation]),
            (TaskJoin, &[ChildExited]),
            (WaitPoint::ResourceLock, &[WakeSource::ResourceUnlocked]),
            (WaitPoint::ExternCall, &[WakeSource::ExternReturned]),
        ] {
            let pending =
                account_wait(point, OutsideAcquire, LockOrder::NotChecked, &[Blocked]).unwrap();
            assert_eq!(pending.wake_debt, WakeDebt::Outstanding);
            assert_eq!(pending.exit_source, None);
            assert_eq!(pending.release_liveness, ReleaseLiveness::OutsideAcquire);
            assert_eq!(
                pending
                    .finite_progress_reasons
                    .iter()
                    .map(|rule| rule.source)
                    .collect::<Vec<_>>(),
                sources,
            );
            for &source in sources {
                let fast = account_wait(
                    point,
                    OutsideAcquire,
                    LockOrder::NotChecked,
                    &[Exited(source)],
                )
                .unwrap();
                assert_eq!(fast.wake_debt, WakeDebt::NotIncurred);
                assert_eq!(fast.exit_source, Some(source));
                let waited = account_wait(
                    point,
                    OutsideAcquire,
                    LockOrder::NotChecked,
                    &[Blocked, Exited(source)],
                )
                .unwrap();
                assert_eq!(waited.wake_debt, WakeDebt::Discharged(source));
                assert_eq!(waited.exit_source, Some(source));
            }
        }
    }

    #[test]
    fn spurious_wakes_and_timeouts_do_not_discharge_or_release() {
        let pending = account_wait(
            ChannelReceive,
            InsideAcquire,
            LockOrder::Passed,
            &[Blocked, RecheckedPending, RecheckedPending, TimeoutElapsed],
        )
        .unwrap();
        assert_eq!(pending.rechecked_pending, 2);
        assert_eq!(pending.wake_debt, WakeDebt::Outstanding);
        assert_eq!(
            pending.release_liveness,
            ReleaseLiveness::BlockedInsideAcquire
        );
        let json = serde_json::to_value(pending).unwrap();
        assert_eq!(json["lock_order"], "passed");
        assert_eq!(json["timeout_guarantee"], "not_guaranteed");
        assert!(json["exit_source"].is_null());
        assert_eq!(
            json["finite_progress_reasons"][0]["source"],
            "channel_filled"
        );
        assert_eq!(
            json["environment_premise_ids"],
            serde_json::json!(ENVIRONMENT_PREMISE_IDS)
        );

        let deadline_only = account_wait(
            TaskJoin,
            OutsideAcquire,
            LockOrder::NotChecked,
            &[TimeoutElapsed],
        )
        .unwrap();
        assert_eq!(deadline_only.wake_debt, WakeDebt::NotIncurred);
        assert_eq!(
            deadline_only.timeout_guarantee,
            TimeoutGuarantee::NotGuaranteed
        );

        let completed = account_wait(
            ChannelReceive,
            InsideAcquire,
            LockOrder::Failed,
            &[
                Blocked,
                RecheckedPending,
                TimeoutElapsed,
                Exited(ChannelFilled),
            ],
        )
        .unwrap();
        assert_eq!(completed.wake_debt, WakeDebt::Discharged(ChannelFilled));
        assert_eq!(
            completed.release_liveness,
            ReleaseLiveness::UnlockNotObserved
        );
        assert_eq!(
            serde_json::to_value(completed).unwrap()["exit_source"],
            "channel_filled"
        );
    }

    #[test]
    fn cancellation_exit_and_guard_release_are_distinct() {
        let mut events = vec![Blocked, RecheckedPending, Exited(CooperativeCancellation)];
        let exited = account_wait(GroupAny, InsideAcquire, LockOrder::Passed, &events).unwrap();
        assert_eq!(
            exited.wake_debt,
            WakeDebt::Discharged(CooperativeCancellation)
        );
        assert_eq!(exited.release_liveness, ReleaseLiveness::UnlockNotObserved);
        events.push(GuardReleased);
        let released = account_wait(GroupAny, InsideAcquire, LockOrder::Failed, &events).unwrap();
        assert_eq!(released.release_liveness, ReleaseLiveness::Released);
        assert_eq!(released.lock_order, LockOrder::Failed);
    }

    #[test]
    fn non_cancellable_points_reject_cancellation_and_rechecks() {
        for point in [TaskJoin, WaitPoint::ResourceLock, WaitPoint::ExternCall] {
            for events in [
                &[Blocked, Exited(CooperativeCancellation)][..],
                &[Blocked, RecheckedPending],
            ] {
                assert!(
                    account_wait(point, OutsideAcquire, LockOrder::NotChecked, events).is_err(),
                    "{point:?} {events:?}"
                );
            }
        }
    }

    #[test]
    fn unobserved_scope_claims_nothing_about_the_guard() {
        for events in [
            &[Blocked][..],
            &[Blocked, Exited(ChannelFilled)],
            &[Exited(ChannelFilled)],
        ] {
            let report = account_wait(
                ChannelReceive,
                WaitScope::Unobserved,
                LockOrder::NotChecked,
                events,
            )
            .unwrap();
            assert_eq!(report.release_liveness, ReleaseLiveness::ScopeUnobserved);
        }
        assert!(account_wait(
            ChannelReceive,
            WaitScope::Unobserved,
            LockOrder::NotChecked,
            &[Exited(ChannelFilled), GuardReleased],
        )
        .is_err());
    }

    #[test]
    fn invalid_transitions_do_not_invent_a_wake_or_unlock() {
        for (point, scope, events) in [
            (
                TaskJoin,
                OutsideAcquire,
                &[Blocked, Exited(CooperativeCancellation)][..],
            ),
            (TaskJoin, OutsideAcquire, &[Blocked, RecheckedPending]),
            (
                ChannelReceive,
                OutsideAcquire,
                &[Blocked, Exited(ChannelDrained)],
            ),
            (ChannelReceive, OutsideAcquire, &[RecheckedPending]),
            (ChannelSend, InsideAcquire, &[Blocked, Blocked]),
            (GroupAny, InsideAcquire, &[Blocked, GuardReleased]),
            (
                GroupAny,
                OutsideAcquire,
                &[Exited(WinnerPublished), GuardReleased],
            ),
            (TaskJoin, InsideAcquire, &[Exited(ChildExited), Blocked]),
            (
                TaskJoin,
                InsideAcquire,
                &[Exited(ChildExited), Exited(ChildExited)],
            ),
        ] {
            assert!(account_wait(point, scope, LockOrder::NotChecked, events).is_err());
        }
    }
}
