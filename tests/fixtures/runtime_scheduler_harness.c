/*
 * Deterministic scheduler and runtime mutation test harness (#2071).
 *
 * Compiled ONLY in test builds against `runtime/mumei_runtime.c` with
 * `-DMUMEI_RUNTIME_TEST_HOOKS`. Production builds never include this file
 * or enable the test hooks.
 *
 * Usage:
 *   runtime_scheduler_harness <schedule> <seed> <fault>
 *
 * Emits line-buffered trace records to stdout so that even if an injected
 * fault stalls a waiter and the supervising runner terminates this subprocess
 * after its wall-clock protection budget, the partial call path up to the
 * stall point is preserved.
 */

#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* Runtime APIs from runtime/mumei_runtime.c */
void __mumei_chan_send(int64_t chan_id, int64_t value);
int64_t __mumei_chan_send_owned(int64_t chan_id, int64_t value);
int64_t __mumei_chan_recv(int64_t chan_id);
void __mumei_task_group_reset(int64_t group_id);
void __mumei_task_group_enter(int64_t group_id);
void __mumei_task_group_leave(void);
void __mumei_task_group_cancel(int64_t group_id);
void __mumei_task_group_any_wait(int64_t group_id);
int64_t __mumei_task_group_any_flag(int64_t group_id);
int64_t __mumei_task_group_should_cancel(int64_t group_id);
int64_t __mumei_task_group_should_cancel_current(void);
int64_t __mumei_task_group_complete(int64_t group_id, int64_t result, int64_t *result_ptr);

/* Test-only hook APIs enabled by -DMUMEI_RUNTIME_TEST_HOOKS */
typedef enum {
    MUMEI_HOOK_SCHED_CHAN_SEND_ENTRY = 1,
    MUMEI_HOOK_SCHED_CHAN_RECV_ENTRY = 2,
    MUMEI_HOOK_SCHED_GROUP_WAIT_ENTRY = 3,
    MUMEI_HOOK_SCHED_GROUP_COMPLETE_ENTRY = 4,
    MUMEI_HOOK_SCHED_GROUP_CANCEL_ENTRY = 5,
    MUMEI_HOOK_SCHED_TASK_JOIN_ENTRY = 6,
    MUMEI_HOOK_WAIT_CHAN_SEND_ENTER = 10,
    MUMEI_HOOK_WAIT_CHAN_SEND_EXIT = 11,
    MUMEI_HOOK_WAIT_CHAN_RECV_ENTER = 12,
    MUMEI_HOOK_WAIT_CHAN_RECV_EXIT = 13,
    MUMEI_HOOK_WAIT_GROUP_ANY_ENTER = 14,
    MUMEI_HOOK_WAIT_GROUP_ANY_EXIT = 15,
    MUMEI_HOOK_NOTIFY_CHAN_SEND = 20,
    MUMEI_HOOK_NOTIFY_CHAN_RECV = 21,
    MUMEI_HOOK_NOTIFY_GROUP_COMPLETE = 22,
    MUMEI_HOOK_NOTIFY_CANCEL_GROUPS = 23,
    MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS = 24,
    MUMEI_HOOK_EVENT_CHAN_SEND_DONE = 30,
    MUMEI_HOOK_EVENT_CHAN_RECV_DONE = 31,
    MUMEI_HOOK_EVENT_GROUP_WAIT_DONE = 32,
    MUMEI_HOOK_EVENT_GROUP_COMPLETE_DONE = 33,
    MUMEI_HOOK_EVENT_GROUP_CANCEL_START = 34,
    MUMEI_HOOK_EVENT_GROUP_CANCEL_DONE = 35,
    MUMEI_HOOK_EVENT_TASK_JOIN_EXIT = 36
} mumei_test_hook_event_t;

typedef enum {
    MUMEI_FAULT_NONE = 0,
    MUMEI_FAULT_DROP_CANCEL_CHAN_BROADCAST = 1,
    MUMEI_FAULT_DROP_CANCEL_GROUP_BROADCAST = 2,
    MUMEI_FAULT_CANCEL_CONSUMES_QUEUED_VALUE = 3,
    MUMEI_FAULT_COMPLETE_ALLOWS_DOUBLE_WINNER = 4,
    MUMEI_FAULT_DROP_SEND_WAKEUP = 5,
    MUMEI_FAULT_DROP_COMPLETE_SIGNAL = 6
} mumei_test_fault_t;

typedef void (*mumei_test_hook_fn)(mumei_test_hook_event_t event,
                                   int64_t target_id,
                                   int64_t detail);

void __mumei_test_set_hook(mumei_test_hook_fn fn);
void __mumei_test_set_fault(int fault_kind);
int __mumei_test_task_join(pthread_t thread, void **retval, int64_t task_tag);

#define MAX_RECORDED_EVENTS 512

typedef struct {
    mumei_test_hook_event_t event;
    int64_t target_id;
    int64_t detail;
} recorded_event_t;

static pthread_mutex_t g_sched_mu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t g_sched_cv = PTHREAD_COND_INITIALIZER;
static recorded_event_t g_events[MAX_RECORDED_EVENTS];
static int g_event_count = 0;

static const char *event_name(mumei_test_hook_event_t ev) {
    switch (ev) {
        case MUMEI_HOOK_SCHED_CHAN_SEND_ENTRY: return "sched_chan_send_entry";
        case MUMEI_HOOK_SCHED_CHAN_RECV_ENTRY: return "sched_chan_recv_entry";
        case MUMEI_HOOK_SCHED_GROUP_WAIT_ENTRY: return "sched_group_wait_entry";
        case MUMEI_HOOK_SCHED_GROUP_COMPLETE_ENTRY: return "sched_group_complete_entry";
        case MUMEI_HOOK_SCHED_GROUP_CANCEL_ENTRY: return "sched_group_cancel_entry";
        case MUMEI_HOOK_SCHED_TASK_JOIN_ENTRY: return "sched_task_join_entry";
        case MUMEI_HOOK_WAIT_CHAN_SEND_ENTER: return "wait_chan_send_enter";
        case MUMEI_HOOK_WAIT_CHAN_SEND_EXIT: return "wait_chan_send_exit";
        case MUMEI_HOOK_WAIT_CHAN_RECV_ENTER: return "wait_chan_recv_enter";
        case MUMEI_HOOK_WAIT_CHAN_RECV_EXIT: return "wait_chan_recv_exit";
        case MUMEI_HOOK_WAIT_GROUP_ANY_ENTER: return "wait_group_any_enter";
        case MUMEI_HOOK_WAIT_GROUP_ANY_EXIT: return "wait_group_any_exit";
        case MUMEI_HOOK_NOTIFY_CHAN_SEND: return "notify_chan_send";
        case MUMEI_HOOK_NOTIFY_CHAN_RECV: return "notify_chan_recv";
        case MUMEI_HOOK_NOTIFY_GROUP_COMPLETE: return "notify_group_complete";
        case MUMEI_HOOK_NOTIFY_CANCEL_GROUPS: return "notify_cancel_groups";
        case MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS: return "notify_cancel_channels";
        case MUMEI_HOOK_EVENT_CHAN_SEND_DONE: return "chan_send_done";
        case MUMEI_HOOK_EVENT_CHAN_RECV_DONE: return "chan_recv_done";
        case MUMEI_HOOK_EVENT_GROUP_WAIT_DONE: return "group_wait_done";
        case MUMEI_HOOK_EVENT_GROUP_COMPLETE_DONE: return "group_complete_done";
        case MUMEI_HOOK_EVENT_GROUP_CANCEL_START: return "group_cancel_start";
        case MUMEI_HOOK_EVENT_GROUP_CANCEL_DONE: return "group_cancel_done";
        case MUMEI_HOOK_EVENT_TASK_JOIN_EXIT: return "task_join_exit";
        default: return "unknown";
    }
}

/*
 * Leaf-lock hook callback: records events in order, flushes stdout
 * immediately, and notifies scheduler waiters. Never calls back into
 * mumei_runtime.c while holding g_sched_mu.
 */
static void on_runtime_hook(mumei_test_hook_event_t ev, int64_t target_id, int64_t detail) {
    pthread_mutex_lock(&g_sched_mu);
    if (g_event_count < MAX_RECORDED_EVENTS) {
        g_events[g_event_count].event = ev;
        g_events[g_event_count].target_id = target_id;
        g_events[g_event_count].detail = detail;
        g_event_count++;
    }
    printf("EVENT %s(target=%lld,detail=%lld)\n",
           event_name(ev), (long long)target_id, (long long)detail);
    fflush(stdout);
    pthread_cond_broadcast(&g_sched_cv);
    pthread_mutex_unlock(&g_sched_mu);
}

static int count_event_locked(mumei_test_hook_event_t ev, int64_t target_id) {
    int count = 0;
    for (int i = 0; i < g_event_count; i++) {
        if (g_events[i].event == ev && g_events[i].target_id == target_id) {
            count++;
        }
    }
    return count;
}

static void wait_for_event_count(mumei_test_hook_event_t ev, int64_t target_id, int min_count) {
    pthread_mutex_lock(&g_sched_mu);
    while (count_event_locked(ev, target_id) < min_count) {
        pthread_cond_wait(&g_sched_cv, &g_sched_mu);
    }
    pthread_mutex_unlock(&g_sched_mu);
}

static int find_event_index(mumei_test_hook_event_t ev, int64_t target_id) {
    pthread_mutex_lock(&g_sched_mu);
    int idx = -1;
    for (int i = 0; i < g_event_count; i++) {
        if (g_events[i].event == ev && g_events[i].target_id == target_id) {
            idx = i;
            break;
        }
    }
    pthread_mutex_unlock(&g_sched_mu);
    return idx;
}

static int fail_assertion(const char *msg) {
    printf("ASSERT_FAIL %s\n", msg);
    fflush(stdout);
    return 2;
}

/* ---------------- Schedule 1: blocked_recv_woken_by_cancel ---------------- */
typedef struct {
    int64_t group_id;
    int64_t chan_id;
    int64_t recv_val;
    int64_t cancel_flag;
} blocked_recv_args_t;

static void *blocked_recv_worker(void *arg) {
    blocked_recv_args_t *a = (blocked_recv_args_t *)arg;
    __mumei_task_group_enter(a->group_id);
    a->recv_val = __mumei_chan_recv(a->chan_id);
    a->cancel_flag = __mumei_task_group_should_cancel_current();
    __mumei_task_group_leave();
    return NULL;
}

static int run_blocked_recv_woken_by_cancel(uint64_t seed) {
    (void)seed;
    const int64_t group_id = 1;
    const int64_t chan_id = 0;
    __mumei_task_group_reset(group_id);

    blocked_recv_args_t args = { group_id, chan_id, -1, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, blocked_recv_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    /* Deterministic barrier: wait until receiver holds ch->mu and enters cond_wait. */
    wait_for_event_count(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id, 1);
    __mumei_task_group_cancel(group_id);
    if (__mumei_test_task_join(tid, NULL, 1) != 0) {
        return fail_assertion("task join failed");
    }

    if (args.recv_val != 0 || args.cancel_flag != 1) {
        return fail_assertion("cancelled blocked recv must return 0 with cancel_flag=1");
    }

    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id);
    int i_cancel_start = find_event_index(MUMEI_HOOK_EVENT_GROUP_CANCEL_START, group_id);
    int i_cancel_chan = find_event_index(MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS, group_id);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_EXIT, chan_id);
    int i_recv_done = find_event_index(MUMEI_HOOK_EVENT_CHAN_RECV_DONE, chan_id);
    int i_join_exit = find_event_index(MUMEI_HOOK_EVENT_TASK_JOIN_EXIT, 1);

    /*
     * group->cancelled is published before NOTIFY_CANCEL_CHANNELS, so a
     * POSIX spurious wakeup between the two could log wait_exit before
     * cancel_chan; require wait_enter < cancel_start < cancel_chan and
     * wait_enter < wait_exit < recv_done < join_exit.
     */
    if (!(i_wait_enter >= 0 && i_wait_enter < i_cancel_start &&
          i_cancel_start < i_cancel_chan && i_wait_enter < i_wait_exit &&
          i_wait_exit < i_recv_done && i_recv_done < i_join_exit)) {
        return fail_assertion("event order mismatch for blocked_recv_woken_by_cancel");
    }

    /* Channel must still be usable after the cancelled receiver exited. */
    __mumei_chan_send(chan_id, 55);
    if (__mumei_chan_recv(chan_id) != 55) {
        return fail_assertion("post-cancel channel send/recv did not return 55");
    }
    return 0;
}

/* ----------- Schedule 2: cancelled_recv_preserves_queued_value ----------- */
typedef struct {
    int64_t chan_id;
    int64_t sentinel;
    int stop_helper;
} sentinel_sender_args_t;

static void *sentinel_sender_if_blocked(void *arg) {
    sentinel_sender_args_t *a = (sentinel_sender_args_t *)arg;
    /* Only triggers if the verification recv unexpectedly blocks (fault case). */
    pthread_mutex_lock(&g_sched_mu);
    while (!a->stop_helper &&
           count_event_locked(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, a->chan_id) < 1) {
        pthread_cond_wait(&g_sched_cv, &g_sched_mu);
    }
    int should_send = !a->stop_helper;
    pthread_mutex_unlock(&g_sched_mu);
    if (should_send) {
        __mumei_chan_send(a->chan_id, a->sentinel);
    }
    return NULL;
}

static int run_cancelled_recv_preserves_queued_value(uint64_t seed) {
    (void)seed;
    const int64_t group_id = 1;
    const int64_t chan_id = 0;
    __mumei_chan_send(chan_id, 7);
    __mumei_task_group_reset(group_id);
    __mumei_task_group_enter(group_id);
    __mumei_task_group_cancel(group_id);

    int64_t cancelled_val = __mumei_chan_recv(chan_id);
    int64_t cancel_flag = __mumei_task_group_should_cancel_current();
    __mumei_task_group_leave();

    if (cancelled_val != 0 || cancel_flag != 1) {
        return fail_assertion("cancelled recv must return 0 with cancel_flag=1");
    }

    /*
     * Spawn a sentinel helper that only sends 999 if the follow-up recv
     * unexpectedly blocks (which happens if the cancelled recv consumed 7).
     * This converts the consumed-value fault into a deterministic state failure
     * without waiting on wall-clock timeout or injecting synthetic events.
     */
    sentinel_sender_args_t sargs = { chan_id, 999, 0 };
    pthread_t helper;
    if (pthread_create(&helper, NULL, sentinel_sender_if_blocked, &sargs) != 0) {
        return fail_assertion("pthread_create failed");
    }

    int64_t remaining = __mumei_chan_recv(chan_id);

    pthread_mutex_lock(&g_sched_mu);
    sargs.stop_helper = 1;
    pthread_cond_broadcast(&g_sched_cv);
    pthread_mutex_unlock(&g_sched_mu);

    if (__mumei_test_task_join(helper, NULL, 2) != 0) {
        return fail_assertion("helper join failed");
    }
    if (remaining != 7) {
        return fail_assertion("queued value 7 was lost or overwritten after cancelled recv");
    }
    return 0;
}

/* ---------------- Schedule 3: blocked_send_woken_by_cancel ---------------- */
typedef struct {
    int64_t group_id;
    int64_t chan_id;
    int64_t value;
    int64_t send_ok;
} blocked_send_args_t;

static void *blocked_send_worker(void *arg) {
    blocked_send_args_t *a = (blocked_send_args_t *)arg;
    __mumei_task_group_enter(a->group_id);
    a->send_ok = __mumei_chan_send_owned(a->chan_id, a->value);
    __mumei_task_group_leave();
    return NULL;
}

static int run_blocked_send_woken_by_cancel(uint64_t seed) {
    (void)seed;
    const int64_t group_id = 2;
    const int64_t chan_id = 1;
    __mumei_chan_send(chan_id, 11);
    __mumei_task_group_reset(group_id);

    blocked_send_args_t args = { group_id, chan_id, 22, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, blocked_send_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    wait_for_event_count(MUMEI_HOOK_WAIT_CHAN_SEND_ENTER, chan_id, 1);
    __mumei_task_group_cancel(group_id);
    if (__mumei_test_task_join(tid, NULL, 3) != 0) {
        return fail_assertion("sender join failed");
    }

    if (args.send_ok != 0) {
        return fail_assertion("cancelled blocked send_owned must return 0");
    }
    if (__mumei_chan_recv(chan_id) != 11) {
        return fail_assertion("queued value 11 must remain intact after cancelled send");
    }
    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_CHAN_SEND_ENTER, chan_id);
    int i_cancel_start = find_event_index(MUMEI_HOOK_EVENT_GROUP_CANCEL_START, group_id);
    int i_cancel_chan = find_event_index(MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS, group_id);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_CHAN_SEND_EXIT, chan_id);
    if (!(i_wait_enter >= 0 && i_wait_enter < i_cancel_start &&
          i_cancel_start < i_cancel_chan && i_wait_enter < i_wait_exit)) {
        return fail_assertion("event order mismatch for blocked_send_woken_by_cancel");
    }
    return 0;
}

/* ---------------- Schedule 4: blocked_recv_woken_by_send ---------------- */
typedef struct {
    int64_t chan_id;
    int64_t recv_val;
} plain_recv_args_t;

static void *plain_recv_worker(void *arg) {
    plain_recv_args_t *a = (plain_recv_args_t *)arg;
    a->recv_val = __mumei_chan_recv(a->chan_id);
    return NULL;
}

static int run_blocked_recv_woken_by_send(uint64_t seed) {
    const int64_t chan_id = 2;
    const int64_t payload = (int64_t)(40 + (seed % 50));
    plain_recv_args_t args = { chan_id, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, plain_recv_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    wait_for_event_count(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id, 1);
    if (__mumei_chan_send_owned(chan_id, payload) != 1) {
        return fail_assertion("send_owned failed");
    }
    if (__mumei_test_task_join(tid, NULL, 4) != 0) {
        return fail_assertion("receiver join failed");
    }

    if (args.recv_val != payload) {
        return fail_assertion("received payload mismatch");
    }
    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id);
    int i_notify = find_event_index(MUMEI_HOOK_NOTIFY_CHAN_SEND, chan_id);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_EXIT, chan_id);
    if (!(i_wait_enter >= 0 && i_wait_enter < i_notify && i_notify < i_wait_exit)) {
        return fail_assertion("event order mismatch for blocked_recv_woken_by_send");
    }
    return 0;
}

/* ------------ Schedule 5: blocked_group_wait_woken_by_cancel ------------ */
typedef struct {
    int64_t group_id;
    int64_t done_after;
    int64_t cancelled_after;
} group_wait_args_t;

static void *group_wait_worker(void *arg) {
    group_wait_args_t *a = (group_wait_args_t *)arg;
    __mumei_task_group_any_wait(a->group_id);
    a->done_after = __mumei_task_group_any_flag(a->group_id);
    a->cancelled_after = __mumei_task_group_should_cancel(a->group_id);
    return NULL;
}

static int run_blocked_group_wait_woken_by_cancel(uint64_t seed) {
    (void)seed;
    const int64_t group_id = 3;
    __mumei_task_group_reset(group_id);

    group_wait_args_t args = { group_id, -1, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, group_wait_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    wait_for_event_count(MUMEI_HOOK_WAIT_GROUP_ANY_ENTER, group_id, 1);
    __mumei_task_group_cancel(group_id);
    if (__mumei_test_task_join(tid, NULL, 5) != 0) {
        return fail_assertion("group waiter join failed");
    }

    if (args.done_after != 0 || args.cancelled_after != 1) {
        return fail_assertion("cancelled group_any_wait must observe done=0, cancelled=1");
    }
    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_GROUP_ANY_ENTER, group_id);
    int i_cancel_start = find_event_index(MUMEI_HOOK_EVENT_GROUP_CANCEL_START, group_id);
    int i_notify = find_event_index(MUMEI_HOOK_NOTIFY_CANCEL_GROUPS, group_id);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_GROUP_ANY_EXIT, group_id);
    if (!(i_wait_enter >= 0 && i_wait_enter < i_cancel_start &&
          i_cancel_start < i_notify && i_wait_enter < i_wait_exit)) {
        return fail_assertion("event order mismatch for blocked_group_wait_woken_by_cancel");
    }
    return 0;
}

/* ----------- Schedule 6: blocked_group_wait_woken_by_complete ----------- */
static int run_blocked_group_wait_woken_by_complete(uint64_t seed) {
    const int64_t group_id = 4;
    const int64_t expected_result = (int64_t)(90 + (seed % 10));
    int64_t result_slot = 0;
    __mumei_task_group_reset(group_id);

    group_wait_args_t args = { group_id, -1, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, group_wait_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    wait_for_event_count(MUMEI_HOOK_WAIT_GROUP_ANY_ENTER, group_id, 1);
    int64_t won = __mumei_task_group_complete(group_id, expected_result, &result_slot);
    if (__mumei_test_task_join(tid, NULL, 6) != 0) {
        return fail_assertion("group waiter join failed");
    }

    if (won != 1 || result_slot != expected_result || args.done_after != 1) {
        return fail_assertion("group_any_wait did not observe completed winner result");
    }
    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_GROUP_ANY_ENTER, group_id);
    int i_notify = find_event_index(MUMEI_HOOK_NOTIFY_GROUP_COMPLETE, group_id);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_GROUP_ANY_EXIT, group_id);
    if (!(i_wait_enter >= 0 && i_wait_enter < i_notify && i_notify < i_wait_exit)) {
        return fail_assertion("event order mismatch for blocked_group_wait_woken_by_complete");
    }
    return 0;
}

/* -------------- Schedule 7: any_group_winner_race_and_join -------------- */
typedef struct {
    int64_t group_id;
    int64_t candidate_val;
    int64_t *result_ptr;
    int wait_for_first;
    int64_t won;
} race_child_args_t;

static void *race_child_worker(void *arg) {
    race_child_args_t *a = (race_child_args_t *)arg;
    __mumei_task_group_enter(a->group_id);
    if (a->wait_for_first) {
        wait_for_event_count(MUMEI_HOOK_EVENT_GROUP_COMPLETE_DONE, a->group_id, 1);
    }
    a->won = __mumei_task_group_complete(a->group_id, a->candidate_val, a->result_ptr);
    if (a->won) {
        __mumei_task_group_cancel(a->group_id);
    }
    __mumei_task_group_leave();
    return NULL;
}

static int run_any_group_winner_race_and_join(uint64_t seed) {
    const int64_t group_id = 5;
    int64_t result_slot = -1;
    __mumei_task_group_reset(group_id);

    /* Seed deterministically selects which child enters complete() first. */
    int child1_first = (seed & 1ULL) == 0ULL;
    race_child_args_t c1 = { group_id, 101, &result_slot, child1_first ? 0 : 1, -1 };
    race_child_args_t c2 = { group_id, 202, &result_slot, child1_first ? 1 : 0, -1 };

    pthread_t t1, t2;
    if (pthread_create(&t1, NULL, race_child_worker, &c1) != 0 ||
        pthread_create(&t2, NULL, race_child_worker, &c2) != 0) {
        return fail_assertion("pthread_create failed");
    }

    if (__mumei_test_task_join(t1, NULL, 71) != 0 ||
        __mumei_test_task_join(t2, NULL, 72) != 0) {
        return fail_assertion("race child join failed");
    }

    int64_t winner_count = c1.won + c2.won;
    int64_t expected_result = child1_first ? 101 : 202;
    if (winner_count != 1) {
        return fail_assertion("any-group winner count must be exactly 1");
    }
    if (result_slot != expected_result) {
        return fail_assertion("any-group winning result does not match first completer");
    }
    return 0;
}

/* ----------- Schedule 8: nested_group_cancel_wakes_blocked_child ----------- */
static int run_nested_group_cancel_wakes_blocked_child(uint64_t seed) {
    (void)seed;
    const int64_t outer_group = 6;
    const int64_t inner_group = 7;
    const int64_t chan_id = 3;

    __mumei_task_group_reset(outer_group);
    __mumei_task_group_enter(outer_group);
    __mumei_task_group_reset(inner_group);
    __mumei_task_group_leave();

    blocked_recv_args_t args = { inner_group, chan_id, -1, -1 };
    pthread_t tid;
    if (pthread_create(&tid, NULL, blocked_recv_worker, &args) != 0) {
        return fail_assertion("pthread_create failed");
    }

    wait_for_event_count(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id, 1);
    __mumei_task_group_cancel(outer_group);
    if (__mumei_test_task_join(tid, NULL, 8) != 0) {
        return fail_assertion("nested child join failed");
    }

    if (args.recv_val != 0 || args.cancel_flag != 1) {
        return fail_assertion("nested child did not observe outer group cancellation");
    }
    int i_wait_enter = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id);
    int i_cancel_start = find_event_index(MUMEI_HOOK_EVENT_GROUP_CANCEL_START, outer_group);
    int i_cancel_chan = find_event_index(MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS, outer_group);
    int i_wait_exit = find_event_index(MUMEI_HOOK_WAIT_CHAN_RECV_EXIT, chan_id);
    if (!(i_wait_enter >= 0 && i_wait_enter < i_cancel_start &&
          i_cancel_start < i_cancel_chan && i_wait_enter < i_wait_exit)) {
        return fail_assertion("event order mismatch for nested_group_cancel_wakes_blocked_child");
    }
    return 0;
}

static int parse_fault(const char *name, int *out_fault) {
    if (strcmp(name, "none") == 0) {
        *out_fault = MUMEI_FAULT_NONE;
        return 0;
    }
    if (strcmp(name, "drop_cancel_chan_broadcast") == 0) {
        *out_fault = MUMEI_FAULT_DROP_CANCEL_CHAN_BROADCAST;
        return 0;
    }
    if (strcmp(name, "drop_cancel_group_broadcast") == 0) {
        *out_fault = MUMEI_FAULT_DROP_CANCEL_GROUP_BROADCAST;
        return 0;
    }
    if (strcmp(name, "cancel_consumes_queued_value") == 0) {
        *out_fault = MUMEI_FAULT_CANCEL_CONSUMES_QUEUED_VALUE;
        return 0;
    }
    if (strcmp(name, "complete_allows_double_winner") == 0) {
        *out_fault = MUMEI_FAULT_COMPLETE_ALLOWS_DOUBLE_WINNER;
        return 0;
    }
    if (strcmp(name, "drop_send_wakeup") == 0) {
        *out_fault = MUMEI_FAULT_DROP_SEND_WAKEUP;
        return 0;
    }
    if (strcmp(name, "drop_complete_signal") == 0) {
        *out_fault = MUMEI_FAULT_DROP_COMPLETE_SIGNAL;
        return 0;
    }
    return -1;
}

int main(int argc, char **argv) {
    if (argc != 4) {
        fprintf(stderr, "usage: %s <schedule> <seed> <fault>\n", argv[0]);
        return 1;
    }

    const char *schedule = argv[1];
    char *endptr = NULL;
    unsigned long long seed_ull = strtoull(argv[2], &endptr, 10);
    if (endptr == argv[2] || *endptr != '\0') {
        fprintf(stderr, "invalid seed: %s\n", argv[2]);
        return 1;
    }
    uint64_t seed = (uint64_t)seed_ull;

    const char *fault_name = argv[3];
    int fault_kind = MUMEI_FAULT_NONE;
    if (parse_fault(fault_name, &fault_kind) != 0) {
        fprintf(stderr, "unknown fault: %s\n", fault_name);
        return 1;
    }

    setvbuf(stdout, NULL, _IOLBF, 0);
    printf("META schedule=%s seed=%llu fault=%s\n",
           schedule, (unsigned long long)seed, fault_name);
    fflush(stdout);

    __mumei_test_set_fault(fault_kind);
    __mumei_test_set_hook(on_runtime_hook);

    int rc = 1;
    if (strcmp(schedule, "blocked_recv_woken_by_cancel") == 0) {
        rc = run_blocked_recv_woken_by_cancel(seed);
    } else if (strcmp(schedule, "cancelled_recv_preserves_queued_value") == 0) {
        rc = run_cancelled_recv_preserves_queued_value(seed);
    } else if (strcmp(schedule, "blocked_send_woken_by_cancel") == 0) {
        rc = run_blocked_send_woken_by_cancel(seed);
    } else if (strcmp(schedule, "blocked_recv_woken_by_send") == 0) {
        rc = run_blocked_recv_woken_by_send(seed);
    } else if (strcmp(schedule, "blocked_group_wait_woken_by_cancel") == 0) {
        rc = run_blocked_group_wait_woken_by_cancel(seed);
    } else if (strcmp(schedule, "blocked_group_wait_woken_by_complete") == 0) {
        rc = run_blocked_group_wait_woken_by_complete(seed);
    } else if (strcmp(schedule, "any_group_winner_race_and_join") == 0) {
        rc = run_any_group_winner_race_and_join(seed);
    } else if (strcmp(schedule, "nested_group_cancel_wakes_blocked_child") == 0) {
        rc = run_nested_group_cancel_wakes_blocked_child(seed);
    } else {
        fprintf(stderr, "unknown schedule: %s\n", schedule);
        return 1;
    }

    if (rc == 0) {
        printf("RESULT completed=1 assertions_passed=1\n");
        fflush(stdout);
    }
    return rc;
}
