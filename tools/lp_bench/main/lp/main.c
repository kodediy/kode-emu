/* What runs in the LP core. */
#include <stdint.h>
#include <string.h>

#include "../shared.h"
#include "ulp_lp_core.h"
#include "ulp_lp_core_gpio.h"
#include "ulp_lp_core_i2c.h"
#include "ulp_lp_core_interrupts.h"
#include "ulp_lp_core_lp_timer_shared.h"
#include "ulp_lp_core_print.h"
#include "ulp_lp_core_uart.h"
#include "ulp_lp_core_utils.h"

volatile uint32_t job, runs, result, cause;
volatile int32_t error;
static volatile uint32_t s_alarms;

void LP_CORE_ISR_ATTR ulp_lp_core_lp_timer_intr_handler(void)
{
    ulp_lp_core_lp_timer_intr_clear();
    s_alarms++;
}

static uint32_t maths(void)
{
    volatile int32_t a = -7, b = 3;
    volatile uint32_t u = 0xfffffff9;
    volatile int64_t big = 0x123456789LL;
    volatile uint8_t bytes[5] = {1, 2, 3, 4, 5};
    uint32_t wrong = 0;
    wrong |= (a / b != -2) << 0 | (a % b != -1) << 1 | (u / 3 != 0x55555553) << 2 | (a * b != -21) << 3;
    wrong |= (big * 1000 != 0x123456789LL * 1000) << 4 | (a >> 1 != -4) << 5 | (u >> 28 != 15) << 6;
    wrong |= (*(volatile int8_t *)&u != -7) << 7 | (*(volatile uint16_t *)(bytes + 2) != 0x0403) << 8;
    uint32_t n = 5;
    wrong |= (__atomic_fetch_add(&n, 3, __ATOMIC_SEQ_CST) != 5 || n != 8) << 9;
    uint32_t want = 8;
    wrong |= (!__atomic_compare_exchange_n(&n, &want, 20, false, __ATOMIC_SEQ_CST, __ATOMIC_SEQ_CST) || n != 20) << 10;
    volatile int32_t zero = 0;
    wrong |= (a / zero != -1 || a % zero != -7) << 11;
    char text[8];
    memset(text, 'x', sizeof text);
    memcpy(text, "hello", 6);
    wrong |= (strlen(text) != 5 || strcmp(text, "hello")) << 12;
    return wrong;
}

int main(void)
{
    runs++;
    cause = ulp_lp_core_get_wakeup_cause();
    switch (job) {
    case COUNT:
        result += 10;
        break;
    case MATHS:
        result = maths();
        break;
    case WAKE:
        if (runs == 3) {
            ulp_lp_core_wakeup_main_processor();
            ulp_lp_core_lp_timer_disable();
        }
        break;
    case LEVEL:
        for (int i = 0; i < 40; i++) {
            result = ulp_lp_core_gpio_get_level(PAD_IN);
            ulp_lp_core_gpio_set_level(PAD_OUT, result);
            ulp_lp_core_delay_us(5000);
        }
        break;
    case CHARGER: {
        uint8_t reg = 0, id = 0;
        error = lp_core_i2c_master_write_read_device(LP_I2C_NUM_0, 0x6b, &reg, 1, &id, 1, 50000);
        result = id;
        break;
    }
    case ALARM:
        s_alarms = 0;
        ulp_lp_core_intr_enable();
        ulp_lp_core_lp_timer_intr_enable(true);
        ulp_lp_core_lp_timer_set_wakeup_time(20000);
        while (!s_alarms) {
            ulp_lp_core_wait_for_intr();
        }
        ulp_lp_core_intr_disable();
        result = s_alarms;
        break;
    case TALK:
        lp_core_printf("LP core says %d, 0x%x and %s\n", -5, 0xbeef, "hello");
        error = lp_core_uart_write_bytes(LP_UART_NUM_0, "by the LP UART\n", 15, 5000);
        result = 1;
        break;
    case ANSWER:
        result = 0xcafe;
        break;
    }
    return 0;
}
