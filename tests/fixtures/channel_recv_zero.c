#include <stdint.h>

void __mumei_chan_send(int64_t channel, int64_t value);
int64_t __mumei_chan_recv(int64_t channel);
int64_t __mumei_task_group_should_cancel_current(void);

int main(void) {
    __mumei_chan_send(0, 0);
    const int64_t value = __mumei_chan_recv(0);
    return value == 0 && __mumei_task_group_should_cancel_current() == 0 ? 0 : 1;
}
