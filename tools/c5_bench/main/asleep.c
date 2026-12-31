/* Every way an ESP32-C5 has to sleep and to wake. Outside, IO1 and IO3 go low,
 * and IO2 high, for a tenth of each second, and then a key comes on the console. */
#include <inttypes.h>
#include <stdio.h>

#include "bench.h"
#include "driver/gpio.h"
#include "driver/uart.h"
#include "driver/uart_wakeup.h"
#include "esp_err.h"
#include "esp_rom_serial_output.h"
#include "esp_sleep.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "soc/rtc.h"

uint64_t esp_rtc_get_time_us(void);

RTC_DATA_ATTR static int s_boots;

static void light(const char *what)
{
    esp_rom_output_tx_wait_idle(0);
    TickType_t tick = xTaskGetTickCount();
    int64_t timer = esp_timer_get_time(), rtc = esp_rtc_get_time_us();
    esp_err_t err = esp_light_sleep_start();
    timer = esp_timer_get_time() - timer;
    rtc = esp_rtc_get_time_us() - rtc;
    printf("light, %s: %s cause 0x%" PRIx32 " esp_timer %" PRId64 " us rtc %" PRId64 " us ticks %" PRIu32
           " ext1 0x%llx\n",
           what, esp_err_to_name(err), esp_sleep_get_wakeup_causes(), timer, rtc, xTaskGetTickCount() - tick,
           esp_sleep_get_ext1_wakeup_status());
    esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_ALL);
}

static void wait_for(gpio_num_t pin, int level)
{
    while (gpio_get_level(pin) != level) {
        vTaskDelay(1);
    }
}

static void clocks(void)
{
    static const struct {
        soc_clk_freq_calculation_src_t which;
        const char *name;
    } all[] = {{CLK_CAL_RTC_SLOW, "slow clock"}, {CLK_CAL_RC_SLOW, "RC_SLOW"}, {CLK_CAL_32K_XTAL, "32 kHz crystal"}};
    printf("slow clock from %d:", rtc_clk_slow_src_get());
    for (int i = 0; i < 3; i++) {
        uint32_t period = rtc_clk_cal(all[i].which, 1024);
        printf(" %s %" PRIu32 " Hz", all[i].name, period ? (uint32_t)((1000000ULL << RTC_CLK_CAL_FRACT) / period) : 0);
    }
    printf("\n");
}

static void deep(const char *what)
{
    printf("deep, %s\n", what);
    esp_rom_output_tx_wait_idle(0);
    esp_deep_sleep_start();
}

void asleep(void)
{
    s_boots++;
    printf("boot %d reset %d cause 0x%" PRIx32 " rtc %" PRIu64 " us esp_timer %" PRId64 " us ext1 0x%llx gpio 0x%llx\n",
           s_boots, esp_reset_reason(), esp_sleep_get_wakeup_causes(), esp_rtc_get_time_us(), esp_timer_get_time(),
           esp_sleep_get_ext1_wakeup_status(), esp_sleep_get_gpio_wakeup_status());
    gpio_config_t in = {.pin_bit_mask = 0xE, .mode = GPIO_MODE_INPUT};
    gpio_config(&in);
    switch (s_boots) {
    case 1:
        clocks();
        esp_sleep_enable_timer_wakeup(200000);
        light("200 ms");

        gpio_wakeup_enable(GPIO_NUM_3, GPIO_INTR_LOW_LEVEL);
        wait_for(GPIO_NUM_3, 1);
        esp_sleep_enable_gpio_wakeup();
        esp_sleep_enable_timer_wakeup(3000000);
        light("IO3 low");
        wait_for(GPIO_NUM_3, 0);
        esp_sleep_enable_gpio_wakeup();
        light("IO3 low already");
        gpio_wakeup_disable(GPIO_NUM_3);

        wait_for(GPIO_NUM_2, 0);
        esp_sleep_enable_ext1_wakeup_io(1 << 2, ESP_EXT1_WAKEUP_ANY_HIGH);
        esp_sleep_enable_timer_wakeup(3000000);
        light("EXT1, IO2 high");

        uart_wakeup_cfg_t any = {.wakeup_mode = UART_WK_MODE_ACTIVE_THRESH, .rx_edge_threshold = 3};
        uart_wakeup_setup(UART_NUM_0, &any);
        esp_sleep_enable_uart_wakeup(UART_NUM_0);
        esp_sleep_enable_timer_wakeup(3000000);
        light("a key on the console");

        vTaskDelay(pdMS_TO_TICKS(50));
        printf("after 50 ms, tick %" PRIu32 "\n", xTaskGetTickCount());
        esp_sleep_enable_timer_wakeup(500000);
        deep("500 ms");
        break;
    case 2:
        wait_for(GPIO_NUM_1, 1);
        esp_sleep_enable_gpio_wakeup_on_hp_periph_powerdown(1 << 1, ESP_GPIO_WAKEUP_GPIO_LOW);
        esp_sleep_enable_timer_wakeup(3000000);
        deep("IO1 low");
        break;
    case 3:
        wait_for(GPIO_NUM_2, 0);
        esp_sleep_enable_ext1_wakeup_io(1 << 2, ESP_EXT1_WAKEUP_ANY_HIGH);
        esp_sleep_enable_timer_wakeup(3000000);
        deep("EXT1, IO2 high");
        break;
    case 4:
        printf("restarts\n");
        esp_rom_output_tx_wait_idle(0);
        esp_restart();
    }
}
