// SPDX-License-Identifier: GPL-3.0-or-later
// What goes on the expansion header, tried with Espressif's own drivers: README.md.
#include <stdio.h>
#include <string.h>
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "driver/uart.h"
#include "esp_timer.h"
#include "driver/gpio.h"
#include "driver/touch_sens.h"
#include "esp_err.h"

/* The same MH-Z19B on GPIO8 (its RX) and GPIO9 (its TX), asked by each UART in turn. */
static void uarts(void)
{
    static const uint8_t ask[9] = {0xFF, 1, 0x86, 0, 0, 0, 0, 0, 0x79};
    for (int u = 1; u < 5; u++) {
        uart_config_t c = {.baud_rate = 9600, .data_bits = UART_DATA_8_BITS, .parity = UART_PARITY_DISABLE,
                           .stop_bits = UART_STOP_BITS_1, .source_clk = UART_SCLK_DEFAULT};
        esp_err_t e = uart_param_config(u, &c);
        if (!e) e = uart_set_pin(u, 8, 9, -1, -1);
        if (!e) e = uart_driver_install(u, 512, 0, 0, NULL, 0);
        if (e) { printf("uart%d: %s\n", u, esp_err_to_name(e)); continue; }
        uint8_t b[32]; int n = 0;
        for (int i = 0; i < 2 && n <= 0; i++) {
            uart_write_bytes(u, ask, 9);
            n = uart_read_bytes(u, b, 9, pdMS_TO_TICKS(300));
        }
        printf("uart%d: %d bytes back", u, n);
        for (int i = 0; i < n; i++) printf(" %02x", b[i]);
        printf("\n");
        uart_driver_delete(u);
        gpio_reset_pin(8); gpio_reset_pin(9);
    }
}

void module(int turned);

/* As ESP-IDF's own example does: each pad's benchmark first, and from it how
 * much a finger has to add. */
static volatile uint32_t scans;
static volatile uint32_t told[8];
static bool active(touch_sensor_handle_t s, const touch_active_event_data_t *e, void *arg) { told[e->chan_id - 6] |= 1; return false; }
static bool inactive(touch_sensor_handle_t s, const touch_inactive_event_data_t *e, void *arg) { told[e->chan_id - 6] |= 2; return false; }
static bool scanned(touch_sensor_handle_t s, const touch_scan_done_event_data_t *e, void *arg) { scans++; return false; }

static void touch(void)
{
    touch_sensor_handle_t s;
    touch_channel_handle_t ch[8];
    touch_sensor_sample_config_t sample[2] = {TOUCH_SENSOR_V3_DEFAULT_SAMPLE_CONFIG(1, 1, 1), TOUCH_SENSOR_V3_DEFAULT_SAMPLE_CONFIG(2, 1, 1)};
    touch_sensor_config_t cfg = TOUCH_SENSOR_DEFAULT_BASIC_CONFIG(2, sample);
    ESP_ERROR_CHECK(touch_sensor_new_controller(&cfg, &s));
    touch_channel_config_t how = {.active_thresh = {1000, 1000}};
    for (int i = 0; i < 8; i++) ESP_ERROR_CHECK(touch_sensor_new_channel(s, 6 + i, &how, &ch[i]));
    touch_sensor_filter_config_t filter = TOUCH_SENSOR_DEFAULT_FILTER_CONFIG();
    ESP_ERROR_CHECK(touch_sensor_config_filter(s, &filter));
    ESP_ERROR_CHECK(touch_sensor_enable(s));
    for (int i = 0; i < 3; i++) printf("touch: a scan, %s\n", esp_err_to_name(touch_sensor_trigger_oneshot_scanning(s, 2000)));
    ESP_ERROR_CHECK(touch_sensor_disable(s));
    printf("touch: benchmarks");
    for (int i = 0; i < 8; i++) {
        uint32_t b[3] = {0};
        ESP_ERROR_CHECK(touch_channel_read_data(ch[i], TOUCH_CHAN_DATA_TYPE_BENCHMARK, b));
        printf(" %lu/%lu", (unsigned long)b[0], (unsigned long)b[1]);
        touch_channel_config_t its = {.active_thresh = {b[0] / 10, b[1] / 10}};
        ESP_ERROR_CHECK(touch_sensor_reconfig_channel(ch[i], &its));
    }
    printf("\n");
    touch_event_callbacks_t cbs = {.on_active = active, .on_inactive = inactive, .on_scan_done = scanned};
    ESP_ERROR_CHECK(touch_sensor_register_callbacks(s, &cbs, NULL));
    ESP_ERROR_CHECK(touch_sensor_enable(s));
    ESP_ERROR_CHECK(touch_sensor_start_continuous_scanning(s));
    printf("touch: on\n");
    int64_t worst = 0;
    for (int k = 0; k < 300; k++) {
        vTaskDelay(pdMS_TO_TICKS(20));
        for (int i = 0; i < 8; i++) {
            uint32_t now[3], base[3];
            int64_t t = esp_timer_get_time();
            touch_channel_read_data(ch[i], TOUCH_CHAN_DATA_TYPE_SMOOTH, now);
            touch_channel_read_data(ch[i], TOUCH_CHAN_DATA_TYPE_BENCHMARK, base);
            t = esp_timer_get_time() - t;
            if (t > worst) worst = t;
            uint32_t what = told[i];
            told[i] = 0;
            if (what) printf("touch: IO%d%s%s, reads %lu over %lu\n", 8 + i, what & 1 ? " touched" : "", what & 2 ? " let go" : "", (unsigned long)now[0], (unsigned long)base[0]);
        }
    }
    printf("touch: %lu scans told of, a pad read in %lld us at most\n", (unsigned long)scans, worst);
    ESP_ERROR_CHECK(touch_sensor_stop_continuous_scanning(s));
    ESP_ERROR_CHECK(touch_sensor_disable(s));
    for (int i = 0; i < 8; i++) ESP_ERROR_CHECK(touch_sensor_del_channel(ch[i]));
    ESP_ERROR_CHECK(touch_sensor_del_controller(s));
}

void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(500));
    touch();
    uarts();
    for (int n = 0;; n++) {
        module(n & 1);
        vTaskDelay(pdMS_TO_TICKS(500));
    }
}
