/* The ESP32-P4's LP core, with ESP-IDF alone: a line on the console says what it
 * has to do, and what came of it is said back. */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "driver/gpio.h"
#include "driver/rtc_io.h"
#include "driver/usb_serial_jtag.h"
#include "driver/usb_serial_jtag_vfs.h"
#include "esp_sleep.h"
#include "esp_system.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "lp_core_i2c.h"
#include "lp_core_uart.h"
#include "shared.h"
#include "ulp_lp_core.h"
#include "ulp_main.h"

extern const uint8_t bin_start[] asm("_binary_ulp_main_bin_start");
extern const uint8_t bin_end[] asm("_binary_ulp_main_bin_end");

static void start(uint32_t job, uint32_t every_us, uint32_t source)
{
    ESP_ERROR_CHECK(ulp_lp_core_load_binary(bin_start, bin_end - bin_start));
    ulp_job = job;
    ulp_runs = 0;
    ulp_result = 0;
    ulp_lp_core_cfg_t cfg = {.wakeup_source = source, .lp_timer_sleep_duration_us = every_us};
    ESP_ERROR_CHECK(ulp_lp_core_run(&cfg));
}

static void say(const char *what)
{
    printf("did %s runs=%" PRIu32 " result=%" PRIx32 " error=%" PRId32 " cause=%" PRIx32 "\n", what, ulp_runs, ulp_result, ulp_error, ulp_cause);
}

static void wait(int ms)
{
    vTaskDelay(pdMS_TO_TICKS(ms));
}

void app_main(void)
{
    usb_serial_jtag_driver_config_t usb = USB_SERIAL_JTAG_DRIVER_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(usb_serial_jtag_driver_install(&usb));
    usb_serial_jtag_vfs_use_driver();
    setvbuf(stdin, NULL, _IONBF, 0);
    if (esp_reset_reason() == ESP_RST_DEEPSLEEP) {
        printf("woke causes=%08" PRIx32 " runs=%" PRIu32 "\n", esp_sleep_get_wakeup_causes(), ulp_runs);
    }
    char line[32];
    for (;;) {
        printf("ready\n");
        if (!fgets(line, sizeof line, stdin)) {
            wait(10);
            continue;
        }
        line[strcspn(line, "\r\n")] = 0;
        if (!strcmp(line, "count")) {
            start(COUNT, 100000, ULP_LP_CORE_WAKEUP_SOURCE_LP_TIMER);
            wait(1050);
            say(line);
        } else if (!strcmp(line, "maths")) {
            start(MATHS, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            wait(100);
            say(line);
        } else if (!strcmp(line, "light") || !strcmp(line, "deep")) {
            start(WAKE, 200000, ULP_LP_CORE_WAKEUP_SOURCE_LP_TIMER);
            esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_ALL);
            esp_sleep_enable_timer_wakeup(5000000);
            ESP_ERROR_CHECK(esp_sleep_enable_ulp_wakeup());
            if (line[0] == 'd') {
                esp_deep_sleep_start();
            }
            esp_light_sleep_start();
            printf("woke causes=%08" PRIx32 " runs=%" PRIu32 "\n", esp_sleep_get_wakeup_causes(), ulp_runs);
        } else if (!strcmp(line, "level")) {
            rtc_gpio_init(PAD_IN);
            rtc_gpio_set_direction(PAD_IN, RTC_GPIO_MODE_INPUT_ONLY);
            rtc_gpio_pullup_en(PAD_IN);
            rtc_gpio_init(PAD_OUT);
            rtc_gpio_set_direction(PAD_OUT, RTC_GPIO_MODE_INPUT_OUTPUT);
            start(LEVEL, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            for (int i = 0; i < 5; i++) {
                wait(100);
                printf("in %d out %d\n", (int)rtc_gpio_get_level(PAD_IN), (int)rtc_gpio_get_level(PAD_OUT));
            }
            say(line);
        } else if (!strcmp(line, "drive")) {
            /* The LP pads by the main cores alone: low and high, and let go with its pull-up. */
            rtc_gpio_init(PAD_OUT);
            rtc_gpio_set_direction(PAD_OUT, RTC_GPIO_MODE_INPUT_OUTPUT);
            for (int i = 0; i < 4; i++) {
                rtc_gpio_set_level(PAD_OUT, i & 1);
                printf("set %d is %d %d\n", i & 1, (int)rtc_gpio_get_level(PAD_OUT), gpio_get_level(PAD_OUT));
            }
            rtc_gpio_set_direction(PAD_OUT, RTC_GPIO_MODE_INPUT_ONLY);
            rtc_gpio_pulldown_dis(PAD_OUT);
            rtc_gpio_pullup_en(PAD_OUT);
            printf("up is %d\n", (int)rtc_gpio_get_level(PAD_OUT));
            rtc_gpio_pullup_dis(PAD_OUT);
            rtc_gpio_pulldown_en(PAD_OUT);
            printf("down is %d\n", (int)rtc_gpio_get_level(PAD_OUT));
            rtc_gpio_deinit(PAD_OUT);
            printf("did drive\n");
        } else if (!strcmp(line, "charger")) {
            lp_core_i2c_cfg_t i2c = LP_CORE_I2C_DEFAULT_CONFIG();
            i2c.i2c_pin_cfg.sda_io_num = 4;
            i2c.i2c_pin_cfg.scl_io_num = 5;
            ESP_ERROR_CHECK(lp_core_i2c_master_init(LP_I2C_NUM_0, &i2c));
            start(CHARGER, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            wait(100);
            say(line);
        } else if (!strcmp(line, "alarm")) {
            start(ALARM, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            wait(100);
            say(line);
        } else if (!strcmp(line, "talk")) {
            lp_core_uart_cfg_t uart = LP_CORE_UART_DEFAULT_CONFIG();
            ESP_ERROR_CHECK(lp_core_uart_init(&uart));
            start(TALK, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            wait(100);
            say(line);
        } else if (!strcmp(line, "answer")) {
            start(ANSWER, 0, ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU);
            wait(100);
            say(line);
            ulp_result = 0;
            ulp_lp_core_run(&(ulp_lp_core_cfg_t){.wakeup_source = ULP_LP_CORE_WAKEUP_SOURCE_HP_CPU});
            wait(100);
            say(line);
        } else {
            printf("no such: %s\n", line);
        }
    }
}
