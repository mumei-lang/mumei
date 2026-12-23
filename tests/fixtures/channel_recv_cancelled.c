#include <stdint.h>

void __mumei_chan_send(int64_t channel, int64_t value);
int64_t __mumei_chan_recv(int64_t channel);
void __mumei_task_group_reset(int64_t group);
void __mumei_task_group_enter(int64_t group);
void __mumei_task_group_cancel(int64_t group);
void __mumei_task_group_leave(void);
int64_t __mumei_task_group_should_cancel_current(void);

int main(void) {
    __mumei_chan_send(0, 7);
    __mumei_task_group_reset(1);
    __mumei_task_group_enter(1);
    __mumei_task_group_cancel(1);
    const int64_t value = __mumei_chan_recv(0);
    const int64_t cancelled = __mumei_task_group_should_cancel_current();
    __mumei_task_group_leave();
    return value == 0 && cancelled == 1 && __mumei_chan_recv(0) == 7 ? 0 : 1;
}
