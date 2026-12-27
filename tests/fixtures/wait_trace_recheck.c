/*
 * Two receivers and one value: the receiver that loses the broadcast must
 * recheck. The trace itself is the synchronization point, since `blocked` is
 * written under the channel mutex before the receiver sleeps.
 */
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

void __mumei_chan_send(int64_t chan_id, int64_t value);
int64_t __mumei_chan_recv(int64_t chan_id);

static void *receive(void *arg) {
    (void)arg;
    (void)__mumei_chan_recv(5);
    return NULL;
}

static void await_events(const char *path, const char *event, int expected) {
    struct timespec pause = {0, 1000000};
    for (;;) {
        int seen = 0;
        char line[256];
        FILE *file = fopen(path, "r");
        while (file != NULL && fgets(line, sizeof(line), file) != NULL) {
            seen += strstr(line, event) != NULL;
        }
        if (file != NULL) {
            fclose(file);
        }
        if (seen >= expected) {
            return;
        }
        nanosleep(&pause, NULL);
    }
}

int main(void) {
    const char *path = getenv("MUMEI_WAIT_TRACE");
    if (path == NULL) {
        return 2;
    }
    pthread_t first, second;
    if (pthread_create(&first, NULL, receive, NULL) != 0 ||
        pthread_create(&second, NULL, receive, NULL) != 0) {
        return 3;
    }
    await_events(path, "\"blocked\"", 2);
    __mumei_chan_send(5, 987654321);
    await_events(path, "\"rechecked_pending\"", 1);
    __mumei_chan_send(5, 987654321);
    pthread_join(first, NULL);
    pthread_join(second, NULL);
    return 0;
}
