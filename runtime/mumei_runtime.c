/*
 * Mumei concurrency runtime — minimal C runtime backing the LLVM IR
 * emitted by `mumei-emit-llvm` for `task` / `task_group` / `chan`
 * constructs. Plan 21 — concurrency runtime.
 *
 * The compiler emits direct calls to `pthread_create` / `pthread_join`
 * for tasks (see `mumei-emit-llvm/src/codegen.rs::compile_task_spawn`),
 * so this file does NOT need to wrap them. It only provides the
 * channel-side helpers that the front-end's `send` / `recv` lowerings
 * call into:
 *
 *   void __mumei_chan_send(int64_t chan_id, int64_t value);
 *   int64_t __mumei_chan_send_owned(int64_t chan_id, int64_t value);
 *   int64_t __mumei_chan_recv(int64_t chan_id);
 *   void __mumei_payload_box_alloc_failed(int64_t size);  // noreturn
 *
 * Channels are identified by a small integer handle (i64). The front
 * end currently lowers `chan<T>` literals to `0` (the default
 * channel) and threads the value through unchanged; once the parser
 * grows a `chan_new()` builtin that returns a fresh id, the runtime
 * will already support up to `MUMEI_MAX_CHANNELS` distinct channels.
 *
 * Build (Linux):
 *   cc -O2 -fPIC -c runtime/mumei_runtime.c -o runtime/mumei_runtime.o
 *   ar rcs runtime/libmumei_runtime.a runtime/mumei_runtime.o
 *
 * The `mumei build` driver links the resulting archive (or .o) against
 * the per-atom `.ll` outputs together with `-lpthread`.
 *
 * Setting `MUMEI_WAIT_TRACE` to a file path appends one JSON line per wait
 * event of channel send/recv and the `task_group:any` parent wait, for
 * `mumei_core::wake_debt::reconcile_trace`. The trace is an observation of
 * one run, not a liveness proof. Lines carry ids only, never payload values.
 * Task join and resource locks are called directly by generated code and are
 * not traced.
 */
#define _POSIX_C_SOURCE 200809L

#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdlib.h>
#include <sys/stat.h>
#include <unistd.h>

#define MUMEI_MAX_CHANNELS 256
#define MUMEI_MAX_TASK_GROUPS 1024

#ifdef MUMEI_RUNTIME_TEST_HOOKS
/*
 * Test-only hook and predefined fault-injection layer for deterministic
 * scheduler and runtime mutation testing (#2071). Compiled out completely
 * in production builds so release/default runtime behavior is unchanged.
 */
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

static _Atomic(mumei_test_hook_fn) g_mumei_test_hook = NULL;
static _Atomic int g_mumei_test_fault = MUMEI_FAULT_NONE;

void __mumei_test_set_hook(mumei_test_hook_fn fn) {
    atomic_store_explicit(&g_mumei_test_hook, fn, memory_order_release);
}

void __mumei_test_set_fault(int fault_kind) {
    atomic_store_explicit(&g_mumei_test_fault, fault_kind, memory_order_release);
}

int __mumei_test_get_fault(void) {
    return atomic_load_explicit(&g_mumei_test_fault, memory_order_acquire);
}

static inline void mumei_test_emit_hook(mumei_test_hook_event_t ev,
                                        int64_t target_id,
                                        int64_t detail) {
    mumei_test_hook_fn fn = atomic_load_explicit(&g_mumei_test_hook, memory_order_acquire);
    if (fn != NULL) {
        fn(ev, target_id, detail);
    }
}

int __mumei_test_task_join(pthread_t thread, void **retval, int64_t task_tag) {
    mumei_test_emit_hook(MUMEI_HOOK_SCHED_TASK_JOIN_ENTRY, task_tag, 0);
    int rc = pthread_join(thread, retval);
    mumei_test_emit_hook(MUMEI_HOOK_EVENT_TASK_JOIN_EXIT, task_tag, (int64_t)rc);
    return rc;
}

#define MUMEI_TEST_HOOK(ev, target, detail) mumei_test_emit_hook((ev), (target), (detail))
#define MUMEI_TEST_FAULT_IS(kind) \
    (atomic_load_explicit(&g_mumei_test_fault, memory_order_acquire) == (kind))
#else
#define MUMEI_TEST_HOOK(ev, target, detail) ((void)0)
#define MUMEI_TEST_FAULT_IS(kind) (0)
#endif

typedef struct {
    unsigned long long invocation;
    unsigned long long seq;
    const char *wait_point;
    long long target;
} mumei_wait_trace_t;

static int g_wait_trace_fd = -1;
static pthread_once_t g_wait_trace_once = PTHREAD_ONCE_INIT;
static atomic_ullong g_wait_trace_next_invocation = 1;

static void mumei_wait_trace_open(void) {
    const char *path = getenv("MUMEI_WAIT_TRACE");
    if (path == NULL || path[0] == '\0') {
        return;
    }
    int saved_errno = errno;
    int cancel_state;
    /* open() and friends are cancellation points; tracing must not add one. */
    (void)pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, &cancel_state);
    /* O_NOFOLLOW and the owner check keep another user of a shared directory
     * from redirecting the trace; O_NONBLOCK keeps a FIFO from stalling a
     * wait. */
    int fd = open(path, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK,
                  0600);
    /* A standard stream that was closed at startup must not alias the trace. */
    if (fd >= 0 && fd <= STDERR_FILENO) {
        int low_fd = fd;
        fd = fcntl(low_fd, F_DUPFD_CLOEXEC, STDERR_FILENO + 1);
        (void)close(low_fd);
    }
    struct stat st;
    if (fd >= 0 && fstat(fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_uid == geteuid()) {
        g_wait_trace_fd = fd;
    } else {
        if (fd >= 0) {
            (void)close(fd);
        }
        fprintf(stderr, "[mumei runtime] warning: MUMEI_WAIT_TRACE is not a writable "
                        "regular file owned by this user; wait tracing is disabled\n");
    }
    (void)pthread_setcancelstate(cancel_state, NULL);
    errno = saved_errno;
}

/* Writing past RLIMIT_FSIZE raises SIGXFSZ, which terminates by default. It is
 * blocked and consumed here so that the program's disposition is untouched. */
static void mumei_wait_trace_write(const char *line, size_t len) {
    sigset_t xfsz;
    sigset_t previous;
    sigset_t pending;
    (void)sigemptyset(&xfsz);
    (void)sigaddset(&xfsz, SIGXFSZ);
    (void)pthread_sigmask(SIG_BLOCK, &xfsz, &previous);
    int was_pending = sigpending(&pending) == 0 && sigismember(&pending, SIGXFSZ) == 1;
    if (write(g_wait_trace_fd, line, len) < 0 && errno == EFBIG && !was_pending &&
        sigpending(&pending) == 0 && sigismember(&pending, SIGXFSZ) == 1) {
        int signal_number;
        (void)sigwait(&xfsz, &signal_number);
    }
    (void)pthread_sigmask(SIG_SETMASK, &previous, NULL);
}

/* A line that cannot be written is dropped; `seq` still advances, so the
 * reader rejects a gap instead of reading a partial history as complete. */
static void mumei_wait_trace_emit(mumei_wait_trace_t *trace, const char *event,
                                  const char *source) {
    if (trace->invocation == 0) {
        return;
    }
    char line[256];
    int len = snprintf(line, sizeof(line),
                       "{\"schema\":\"mumei.wait-trace/v1\",\"pid\":%lld,"
                       "\"invocation\":%llu,\"seq\":%llu,\"wait_point\":\"%s\","
                       "\"target\":%lld,\"event\":\"%s\"%s%s%s}\n",
                       (long long)getpid(), trace->invocation, trace->seq++,
                       trace->wait_point, trace->target, event,
                       source != NULL ? ",\"source\":\"" : "",
                       source != NULL ? source : "",
                       source != NULL ? "\"" : "");
    if (len <= 0 || (size_t)len >= sizeof(line)) {
        return;
    }
    int saved_errno = errno;
    int cancel_state;
    /* write() is a cancellation point; tracing must not add one. */
    (void)pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, &cancel_state);
    mumei_wait_trace_write(line, (size_t)len);
    (void)pthread_setcancelstate(cancel_state, NULL);
    errno = saved_errno;
}

static mumei_wait_trace_t mumei_wait_trace_begin(const char *wait_point, int64_t target) {
    mumei_wait_trace_t trace = {0, 0, wait_point, (long long)target};
    (void)pthread_once(&g_wait_trace_once, mumei_wait_trace_open);
    if (g_wait_trace_fd >= 0) {
        trace.invocation =
            atomic_fetch_add_explicit(&g_wait_trace_next_invocation, 1, memory_order_relaxed);
        mumei_wait_trace_emit(&trace, "entered", NULL);
    }
    return trace;
}

typedef struct {
    pthread_mutex_t mu;
    pthread_cond_t cv;
    int64_t value;
    int ready;
    /*
     * `initialized` is read once without the `g_init_mu` lock (the outer
     * check of the double-checked locking pattern in `mumei_chan_get`).
     * Under the C11 memory model that unsynchronized read would be a
     * data race on a plain `int`, so we make the field `_Atomic` and
     * pair acquire-loads with release-stores. On x86-64 this compiles
     * to plain mov instructions; on weaker architectures (ARM, POWER)
     * it inserts the required barriers.
     */
    _Atomic int initialized;
} mumei_chan_t;

static mumei_chan_t g_channels[MUMEI_MAX_CHANNELS];
static pthread_mutex_t g_init_mu = PTHREAD_MUTEX_INITIALIZER;

typedef struct {
    pthread_mutex_t mutex;
    pthread_cond_t cond;
    _Atomic int initialized;
    _Atomic int completed;
    _Atomic int cancelled;
    _Atomic int64_t parent_id;
} MumeiTaskGroupAny;

static MumeiTaskGroupAny g_task_groups[MUMEI_MAX_TASK_GROUPS];
static _Thread_local int64_t g_current_task_group_id = -1;
static pthread_mutex_t g_task_group_init_mu = PTHREAD_MUTEX_INITIALIZER;

static MumeiTaskGroupAny *mumei_task_group_get(int64_t group_id) {
    if (group_id < 0 || group_id >= MUMEI_MAX_TASK_GROUPS) {
        fprintf(stderr,
                "[mumei runtime] fatal: task_group id %lld out of range [0, %d)\n",
                (long long)group_id, MUMEI_MAX_TASK_GROUPS);
        abort();
    }
    MumeiTaskGroupAny *group = &g_task_groups[group_id];
    if (!atomic_load_explicit(&group->initialized, memory_order_acquire)) {
        pthread_mutex_lock(&g_task_group_init_mu);
        if (!atomic_load_explicit(&group->initialized, memory_order_relaxed)) {
            pthread_mutex_init(&group->mutex, NULL);
            pthread_cond_init(&group->cond, NULL);
            atomic_store_explicit(&group->completed, 0, memory_order_relaxed);
            atomic_store_explicit(&group->cancelled, 0, memory_order_relaxed);
            atomic_store_explicit(&group->parent_id, -1, memory_order_relaxed);
            atomic_store_explicit(&group->initialized, 1, memory_order_release);
        }
        pthread_mutex_unlock(&g_task_group_init_mu);
    }
    return group;
}

static void mumei_task_group_broadcast_waiters(void) {
    for (int64_t i = 0; i < MUMEI_MAX_TASK_GROUPS; i++) {
        MumeiTaskGroupAny *group = &g_task_groups[i];
        if (!atomic_load_explicit(&group->initialized, memory_order_acquire)) {
            continue;
        }
        pthread_mutex_lock(&group->mutex);
        pthread_cond_broadcast(&group->cond);
        pthread_mutex_unlock(&group->mutex);
    }
}

void mumei_task_group_any_signal(MumeiTaskGroupAny *group) {
    if (group == NULL) {
        return;
    }
    pthread_mutex_lock(&group->mutex);
    atomic_store_explicit(&group->completed, 2, memory_order_release);
    pthread_cond_signal(&group->cond);
    pthread_mutex_unlock(&group->mutex);
}

int mumei_task_group_any_is_done(MumeiTaskGroupAny *group) {
    if (group == NULL) {
        return 0;
    }
    return atomic_load_explicit(&group->completed, memory_order_acquire) == 2 ? 1 : 0;
}

void mumei_task_group_any_wait(MumeiTaskGroupAny *group) {
    if (group == NULL) {
        return;
    }
    pthread_mutex_lock(&group->mutex);
    while (!mumei_task_group_any_is_done(group) &&
           atomic_load_explicit(&group->cancelled, memory_order_acquire) == 0) {
        pthread_cond_wait(&group->cond, &group->mutex);
    }
    pthread_mutex_unlock(&group->mutex);
}

void __mumei_task_cancel(int64_t task_id) {
    if (task_id == 0) {
        return;
    }
    (void)pthread_cancel((pthread_t)(uintptr_t)task_id);
}

void __mumei_task_group_reset(int64_t group_id) {
    MumeiTaskGroupAny *group = mumei_task_group_get(group_id);
    atomic_store_explicit(&group->completed, 0, memory_order_release);
    atomic_store_explicit(&group->cancelled, 0, memory_order_release);
    atomic_store_explicit(&group->parent_id, g_current_task_group_id, memory_order_release);
}

int64_t __mumei_task_group_any_flag(int64_t group_id) {
    return mumei_task_group_any_is_done(mumei_task_group_get(group_id));
}

void __mumei_task_group_set_completed(int64_t group_id) {
    mumei_task_group_any_signal(mumei_task_group_get(group_id));
}

void __mumei_task_group_enter(int64_t group_id) {
    (void)mumei_task_group_get(group_id);
    g_current_task_group_id = group_id;
}

void __mumei_task_group_leave(void) {
    if (g_current_task_group_id < 0) {
        return;
    }
    MumeiTaskGroupAny *group = mumei_task_group_get(g_current_task_group_id);
    g_current_task_group_id = atomic_load_explicit(&group->parent_id, memory_order_acquire);
}

int64_t __mumei_task_group_should_cancel(int64_t group_id) {
    int64_t current = group_id;
    for (int depth = 0; depth < MUMEI_MAX_TASK_GROUPS && current >= 0; depth++) {
        MumeiTaskGroupAny *group = mumei_task_group_get(current);
        if (atomic_load_explicit(&group->cancelled, memory_order_acquire) != 0) {
            return 1;
        }
        current = atomic_load_explicit(&group->parent_id, memory_order_acquire);
    }
    return 0;
}

int64_t __mumei_task_group_should_cancel_current(void) {
    if (g_current_task_group_id < 0) {
        return 0;
    }
    return __mumei_task_group_should_cancel(g_current_task_group_id);
}

void __mumei_task_group_cancel(int64_t group_id) {
    MUMEI_TEST_HOOK(MUMEI_HOOK_SCHED_GROUP_CANCEL_ENTRY, group_id, 0);
    MumeiTaskGroupAny *group = mumei_task_group_get(group_id);
    atomic_store_explicit(&group->cancelled, 1, memory_order_release);
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_GROUP_CANCEL_START, group_id, 0);
    if (!MUMEI_TEST_FAULT_IS(MUMEI_FAULT_DROP_CANCEL_GROUP_BROADCAST)) {
        MUMEI_TEST_HOOK(MUMEI_HOOK_NOTIFY_CANCEL_GROUPS, group_id, 0);
        mumei_task_group_broadcast_waiters();
    }
    if (!MUMEI_TEST_FAULT_IS(MUMEI_FAULT_DROP_CANCEL_CHAN_BROADCAST)) {
        MUMEI_TEST_HOOK(MUMEI_HOOK_NOTIFY_CANCEL_CHANNELS, group_id, 0);
        for (int64_t i = 0; i < MUMEI_MAX_CHANNELS; i++) {
            mumei_chan_t *ch = &g_channels[i];
            if (!atomic_load_explicit(&ch->initialized, memory_order_acquire)) {
                continue;
            }
            pthread_mutex_lock(&ch->mu);
            pthread_cond_broadcast(&ch->cv);
            pthread_mutex_unlock(&ch->mu);
        }
    }
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_GROUP_CANCEL_DONE, group_id, 0);
}

void __mumei_task_group_any_wait(int64_t group_id) {
    MUMEI_TEST_HOOK(MUMEI_HOOK_SCHED_GROUP_WAIT_ENTRY, group_id, 0);
    MumeiTaskGroupAny *group = mumei_task_group_get(group_id);
    mumei_wait_trace_t trace = mumei_wait_trace_begin("group_any", group_id);
    int blocked = 0;
    pthread_mutex_lock(&group->mutex);
    while (!mumei_task_group_any_is_done(group) && !__mumei_task_group_should_cancel(group_id)) {
        mumei_wait_trace_emit(&trace, blocked ? "rechecked_pending" : "blocked", NULL);
        blocked = 1;
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_GROUP_ANY_ENTER, group_id, 0);
        pthread_cond_wait(&group->cond, &group->mutex);
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_GROUP_ANY_EXIT, group_id, 0);
    }
    int done = mumei_task_group_any_is_done(group);
    pthread_mutex_unlock(&group->mutex);
    mumei_wait_trace_emit(&trace, "exited",
                          done ? "winner_published" : "cooperative_cancellation");
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_GROUP_WAIT_DONE, group_id, done);
}

int64_t __mumei_task_group_complete(int64_t group_id, int64_t result, int64_t *result_ptr) {
    MUMEI_TEST_HOOK(MUMEI_HOOK_SCHED_GROUP_COMPLETE_ENTRY, group_id, result);
    MumeiTaskGroupAny *group = mumei_task_group_get(group_id);
    int expected = 0;
    int won = 0;
    if (MUMEI_TEST_FAULT_IS(MUMEI_FAULT_COMPLETE_ALLOWS_DOUBLE_WINNER) ||
        atomic_compare_exchange_strong_explicit(
            &group->completed, &expected, 1, memory_order_acq_rel, memory_order_acquire)) {
        pthread_mutex_lock(&group->mutex);
        if (result_ptr != NULL) {
            *result_ptr = result;
        }
        atomic_store_explicit(&group->completed, 2, memory_order_release);
        if (!MUMEI_TEST_FAULT_IS(MUMEI_FAULT_DROP_COMPLETE_SIGNAL)) {
            MUMEI_TEST_HOOK(MUMEI_HOOK_NOTIFY_GROUP_COMPLETE, group_id, result);
            pthread_cond_signal(&group->cond);
        }
        pthread_mutex_unlock(&group->mutex);
        won = 1;
    }
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_GROUP_COMPLETE_DONE, group_id, won);
    return won;
}

static void mumei_unlock_mutex_cleanup(void *arg) {
    pthread_mutex_unlock((pthread_mutex_t *)arg);
}

static mumei_chan_t *mumei_chan_get(int64_t chan_id) {
    /*
     * Fail-fast on out-of-range handles. The previous behaviour silently
     * clamped to channel 0, which would quietly alias logically distinct
     * channels once `chan_new()` returns fresh ids — a very hard-to-debug
     * source of spurious rendezvous. Aborting here surfaces the bug at
     * the point of first misuse.
     */
    if (chan_id < 0 || chan_id >= MUMEI_MAX_CHANNELS) {
        fprintf(stderr,
                "[mumei runtime] fatal: chan_id %lld out of range [0, %d)\n",
                (long long)chan_id, MUMEI_MAX_CHANNELS);
        abort();
    }
    mumei_chan_t *ch = &g_channels[chan_id];
    if (!atomic_load_explicit(&ch->initialized, memory_order_acquire)) {
        pthread_mutex_lock(&g_init_mu);
        if (!atomic_load_explicit(&ch->initialized, memory_order_relaxed)) {
            pthread_mutex_init(&ch->mu, NULL);
            pthread_cond_init(&ch->cv, NULL);
            ch->value = 0;
            ch->ready = 0;
            atomic_store_explicit(&ch->initialized, 1, memory_order_release);
        }
        pthread_mutex_unlock(&g_init_mu);
    }
    return ch;
}

/*
 * Send that reports whether the value was enqueued. Returns 1 when the
 * slot was filled and 0 when the send was dropped because the current
 * task group was cancelled. The front-end uses this for payloads whose
 * i64 slot carries ownership of a heap box (by-value aggregates), so the
 * sender can free a box the runtime never handed to a receiver.
 */
int64_t __mumei_chan_send_owned(int64_t chan_id, int64_t value) {
    MUMEI_TEST_HOOK(MUMEI_HOOK_SCHED_CHAN_SEND_ENTRY, chan_id, value);
    mumei_chan_t *ch = mumei_chan_get(chan_id);
    int cancelled = 0;
    int blocked = 0;
    mumei_wait_trace_t trace = mumei_wait_trace_begin("channel_send", chan_id);
    pthread_mutex_lock(&ch->mu);
    pthread_cleanup_push(mumei_unlock_mutex_cleanup, &ch->mu);
    /*
     * Single-slot rendezvous semantics: if a value is already pending,
     * wait for the receiver to drain it. This matches the behaviour
     * the verifier currently models (one outstanding message per
     * channel) and avoids unbounded buffering inside the runtime.
     */
    while (ch->ready) {
        if (__mumei_task_group_should_cancel_current()) {
            cancelled = 1;
            break;
        }
        mumei_wait_trace_emit(&trace, blocked ? "rechecked_pending" : "blocked", NULL);
        blocked = 1;
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_CHAN_SEND_ENTER, chan_id, value);
        pthread_cond_wait(&ch->cv, &ch->mu);
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_CHAN_SEND_EXIT, chan_id, value);
    }
    if (!cancelled && __mumei_task_group_should_cancel_current()) {
        cancelled = 1;
    }
    if (!cancelled) {
        ch->value = value;
        ch->ready = 1;
        if (!MUMEI_TEST_FAULT_IS(MUMEI_FAULT_DROP_SEND_WAKEUP)) {
            MUMEI_TEST_HOOK(MUMEI_HOOK_NOTIFY_CHAN_SEND, chan_id, value);
            pthread_cond_broadcast(&ch->cv);
        }
    }
    pthread_cleanup_pop(1);
    mumei_wait_trace_emit(&trace, "exited",
                          cancelled ? "cooperative_cancellation" : "channel_drained");
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_CHAN_SEND_DONE, chan_id, cancelled ? 0 : 1);
    return cancelled ? 0 : 1;
}

void __mumei_chan_send(int64_t chan_id, int64_t value) {
    (void)__mumei_chan_send_owned(chan_id, value);
}

/* Called by codegen when `malloc` for a boxed aggregate payload (channel
 * message or task result) returns NULL. */
void __mumei_payload_box_alloc_failed(int64_t size) {
    fprintf(stderr,
            "[mumei runtime] fatal: failed to allocate %lld bytes for a boxed "
            "payload\n",
            (long long)size);
    abort();
}

int64_t __mumei_chan_recv(int64_t chan_id) {
    MUMEI_TEST_HOOK(MUMEI_HOOK_SCHED_CHAN_RECV_ENTRY, chan_id, 0);
    mumei_chan_t *ch = mumei_chan_get(chan_id);
    int64_t v = 0;
    int cancelled = 0;
    /* NOTE: on cancellation this returns 0, which a caller cannot
     * distinguish from a legitimately-received 0 — cancellation-aware
     * consumers must check __mumei_task_group_should_cancel_current()
     * after a recv that matters. */
    int blocked = 0;
    mumei_wait_trace_t trace = mumei_wait_trace_begin("channel_recv", chan_id);
    pthread_mutex_lock(&ch->mu);
    pthread_cleanup_push(mumei_unlock_mutex_cleanup, &ch->mu);
    while (!ch->ready) {
        if (__mumei_task_group_should_cancel_current()) {
            cancelled = 1;
            break;
        }
        mumei_wait_trace_emit(&trace, blocked ? "rechecked_pending" : "blocked", NULL);
        blocked = 1;
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_CHAN_RECV_ENTER, chan_id, 0);
        pthread_cond_wait(&ch->cv, &ch->mu);
        MUMEI_TEST_HOOK(MUMEI_HOOK_WAIT_CHAN_RECV_EXIT, chan_id, 0);
    }
    if (!cancelled && __mumei_task_group_should_cancel_current()) {
        cancelled = 1;
    }
    if (!cancelled) {
        v = ch->value;
        ch->ready = 0;
        MUMEI_TEST_HOOK(MUMEI_HOOK_NOTIFY_CHAN_RECV, chan_id, v);
        pthread_cond_broadcast(&ch->cv);
    } else if (MUMEI_TEST_FAULT_IS(MUMEI_FAULT_CANCEL_CONSUMES_QUEUED_VALUE) && ch->ready) {
        ch->ready = 0;
        pthread_cond_broadcast(&ch->cv);
    }
    pthread_cleanup_pop(1);
    mumei_wait_trace_emit(&trace, "exited",
                          cancelled ? "cooperative_cancellation" : "channel_filled");
    MUMEI_TEST_HOOK(MUMEI_HOOK_EVENT_CHAN_RECV_DONE, chan_id, cancelled ? -1 : v);
    if (cancelled) {
        fprintf(stderr,
                "[mumei runtime] warning: chan_recv on channel %lld "
                "cancelled before a value arrived; returning 0\n",
                (long long)chan_id);
    }
    return v;
}

/*
 * Convenience init hook the front-end may call once at program start
 * to materialize channel 0 eagerly. Today this is a no-op because
 * `mumei_chan_get` lazily initializes; kept here for future
 * pre-warming and so the symbol is reachable from `__mumei_chan_init`
 * call sites the codegen may grow later.
 */
void __mumei_chan_init(void) {
    (void)mumei_chan_get(0);
}


#define MUMEI_MAX_NAMED_RESOURCES 128
#define MUMEI_MAX_NAMED_RESOURCE_NAME 128

typedef struct {
    pthread_mutex_t mu;
    char name[MUMEI_MAX_NAMED_RESOURCE_NAME];
    _Atomic int initialized;
} mumei_named_resource_t;

static mumei_named_resource_t g_named_resources[MUMEI_MAX_NAMED_RESOURCES];
static pthread_mutex_t g_named_resource_mu = PTHREAD_MUTEX_INITIALIZER;

static pthread_mutex_t *mumei_named_resource_get(const char *name) {
    if (name == NULL || name[0] == '\0') {
        fprintf(stderr, "[mumei runtime] fatal: empty resource name\n");
        abort();
    }
    /* A name that does not fit must not be truncated — two distinct long
     * names with a common 127-char prefix would otherwise share one mutex. */
    if (strlen(name) >= MUMEI_MAX_NAMED_RESOURCE_NAME) {
        fprintf(stderr,
                "[mumei runtime] fatal: resource name exceeds %d bytes\n",
                MUMEI_MAX_NAMED_RESOURCE_NAME - 1);
        abort();
    }

    pthread_mutex_lock(&g_named_resource_mu);
    int free_slot = -1;
    for (int i = 0; i < MUMEI_MAX_NAMED_RESOURCES; i++) {
        if (atomic_load_explicit(&g_named_resources[i].initialized, memory_order_acquire)) {
            if (strncmp(g_named_resources[i].name, name, MUMEI_MAX_NAMED_RESOURCE_NAME) == 0) {
                pthread_mutex_unlock(&g_named_resource_mu);
                return &g_named_resources[i].mu;
            }
        } else if (free_slot < 0) {
            free_slot = i;
        }
    }

    if (free_slot < 0) {
        pthread_mutex_unlock(&g_named_resource_mu);
        fprintf(stderr, "[mumei runtime] fatal: too many named resources\n");
        abort();
    }

    mumei_named_resource_t *slot = &g_named_resources[free_slot];
    pthread_mutex_init(&slot->mu, NULL);
    snprintf(slot->name, MUMEI_MAX_NAMED_RESOURCE_NAME, "%s", name);
    atomic_store_explicit(&slot->initialized, 1, memory_order_release);
    pthread_mutex_unlock(&g_named_resource_mu);
    return &slot->mu;
}

pthread_mutex_t *__mumei_get_resource_mutex(const char *name) {
    return mumei_named_resource_get(name);
}

int64_t __mumei_effect_stub(const char *effect, const char *operation) {
    (void)effect;
    (void)operation;
    return 0;
}
