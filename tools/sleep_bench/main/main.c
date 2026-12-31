/* Every way the ESP32-P4 sleeps and wakes, one letter each, with nothing of
 * kode-sdk's. Send a line: what it did comes back as "woke ...". */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

#include "driver/gpio.h"
#include "driver/rtc_io.h"
#include "driver/uart.h"
#include "driver/uart_wakeup.h"
#include "driver/usb_serial_jtag.h"
#include "driver/usb_serial_jtag_vfs.h"
#include "esp_attr.h"
#include "esp_sleep.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define EXPANDER  GPIO_NUM_6   /* the buttons' line, an LP pad */
#define C5        GPIO_NUM_2   /* the C5's */
#define HIGH_PAD  GPIO_NUM_35  /* the top button, no LP pad */
#define BACKSTOP  5000000ULL   /* nothing else woke it */

static RTC_DATA_ATTR uint32_t s_boots;
static int s_in_ram;

static void input(gpio_num_t pin, bool up)
{
    gpio_config_t const c = {
        .pin_bit_mask = 1ULL << pin,
        .mode = GPIO_MODE_INPUT,
        .pull_up_en = up,
        .pull_down_en = !up,
    };
    ESP_ERROR_CHECK(gpio_config(&c));
}

static void say(const char *what)
{
    printf("%s causes=%08" PRIx32 " ext1=%" PRIx64 " gpio=%" PRIx64 " reset=%d boots=%" PRIu32 " ram=%d pads=%d%d%d rtc=%d usb=%d t=%lld\n", what,
           esp_sleep_get_wakeup_causes(), esp_sleep_get_ext1_wakeup_status(), esp_sleep_get_gpio_wakeup_status(),
           esp_reset_reason(), s_boots, s_in_ram, gpio_get_level(EXPANDER),
           gpio_get_level(C5), gpio_get_level(HIGH_PAD), (int)rtc_gpio_get_level(EXPANDER),
           usb_serial_jtag_is_connected(), esp_timer_get_time());
}

static void light(void)
{
    fflush(stdout);
    fsync(fileno(stdout));
    int64_t const from = esp_timer_get_time();
    esp_err_t const e = esp_light_sleep_start();
    int64_t const took = esp_timer_get_time() - from;
    printf("slept %lld us, %s\n", took, esp_err_to_name(e));
    say("woke light");
}

static void deep(void)
{
    fflush(stdout);
    fsync(fileno(stdout));
    esp_deep_sleep_start();
}

void app_main(void)
{
    char line[32];

    s_boots++;
    setvbuf(stdin, NULL, _IONBF, 0);
    say(esp_reset_reason() == ESP_RST_DEEPSLEEP ? "woke deep" : "started");
    usb_serial_jtag_driver_config_t usb = USB_SERIAL_JTAG_DRIVER_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(usb_serial_jtag_driver_install(&usb));
    usb_serial_jtag_vfs_use_driver();
    ESP_ERROR_CHECK(uart_driver_install(UART_NUM_0, 256, 0, 0, NULL, 0));
    input(EXPANDER, true);
    input(C5, false);
    input(HIGH_PAD, true);
    for (;;) {
        printf("ready\n");
        fflush(stdout);
        int n = 0;
        while (n < 31) {
            uint8_t b;
            /* From the USB-C, or from a serial port on UART0. */
            if (usb_serial_jtag_read_bytes(&b, 1, 1) == 1 || uart_read_bytes(UART_NUM_0, &b, 1, 0) == 1) {
                if (b == '\n') {
                    break;
                }
                line[n++] = (char)b;
            }
        }
        line[n] = 0;
        s_in_ram++;
        esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_ALL);
        esp_sleep_enable_timer_wakeup(BACKSTOP);
        if (!strcmp(line, "light timer")) {
            esp_sleep_enable_timer_wakeup(300000);
            light();
        } else if (!strcmp(line, "light gpio low")) {
            gpio_wakeup_enable(EXPANDER, GPIO_INTR_LOW_LEVEL);
            esp_sleep_enable_gpio_wakeup();
            light();
            gpio_wakeup_disable(EXPANDER);
        } else if (!strcmp(line, "light gpio high")) {
            gpio_wakeup_enable(C5, GPIO_INTR_HIGH_LEVEL);
            esp_sleep_enable_gpio_wakeup();
            light();
            gpio_wakeup_disable(C5);
        } else if (!strcmp(line, "light gpio 35")) {
            gpio_wakeup_enable(HIGH_PAD, GPIO_INTR_LOW_LEVEL);
            esp_sleep_enable_gpio_wakeup();
            light();
            gpio_wakeup_disable(HIGH_PAD);
        } else if (!strcmp(line, "light ext1")) {
            ESP_ERROR_CHECK(esp_sleep_enable_ext1_wakeup_io(BIT64(EXPANDER), ESP_EXT1_WAKEUP_ANY_LOW));
            light();
        } else if (!strcmp(line, "light uart")) {
            uart_wakeup_cfg_t const c = { .wakeup_mode = UART_WK_MODE_ACTIVE_THRESH, .rx_edge_threshold = 3 };
            ESP_ERROR_CHECK(uart_wakeup_setup(UART_NUM_0, &c));
            ESP_ERROR_CHECK(esp_sleep_enable_uart_wakeup(UART_NUM_0));
            light();
        } else if (!strcmp(line, "deep timer")) {
            esp_sleep_enable_timer_wakeup(300000);
            deep();
        } else if (!strcmp(line, "deep ext1 low")) {
            ESP_ERROR_CHECK(esp_sleep_enable_ext1_wakeup_io(BIT64(EXPANDER), ESP_EXT1_WAKEUP_ANY_LOW));
            deep();
        } else if (!strcmp(line, "deep ext1 only")) {
            /* As kodeOS goes off: no timer. */
            esp_sleep_disable_wakeup_source(ESP_SLEEP_WAKEUP_ALL);
            ESP_ERROR_CHECK(esp_sleep_enable_ext1_wakeup_io(BIT64(EXPANDER), ESP_EXT1_WAKEUP_ANY_LOW));
            deep();
        } else if (!strcmp(line, "deep ext1 high")) {
            ESP_ERROR_CHECK(esp_sleep_enable_ext1_wakeup_io(BIT64(C5), ESP_EXT1_WAKEUP_ANY_HIGH));
            deep();
        } else if (!strcmp(line, "deep gpio")) {
            ESP_ERROR_CHECK(esp_sleep_enable_gpio_wakeup_on_hp_periph_powerdown(BIT64(EXPANDER), ESP_GPIO_WAKEUP_GPIO_LOW));
            deep();
        } else if (!strcmp(line, "crash")) {
            *(volatile int *)4 = 1;
        } else if (!strcmp(line, "pads")) {
            say("woke not");
        } else {
            printf("no such: %s\n", line);
        }
    }
}
