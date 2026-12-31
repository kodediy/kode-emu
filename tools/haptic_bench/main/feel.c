/* SPDX-License-Identifier: MIT */
/* Each built-in vibration of kode-sdk v0.1.6, twice as it is (blue light), twice
 * as proposed (green), three times over, then the next one, for ever. It waits
 * for a button of the cross to begin; one pauses and goes on; the top one ends. */
#include <math.h>
#include <stdio.h>
#include "bench.h"
#include "driver/gpio.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define TOP 35
#define PADS 0x1E /* of the expander, low when pressed */
#define LIMIT_US (30 * 60 * 1000000LL)
enum { OFF, GREEN, BLUE = 4, WHITE = 21 };

static const struct { const char *name; uint8_t n, now, next; uint16_t seg[5]; } VIBE[] = {
    {"click", 1, 60, 100, {12}},
    {"tick", 1, 40, 80, {6}},
    {"double", 3, 60, 100, {12, 80, 12}},
    {"success", 3, 60, 100, {20, 60, 40}},
    {"warning", 5, 70, 100, {40, 80, 40, 80, 40}},
    {"error", 5, 80, 100, {60, 60, 60, 60, 120}},
};
static i2c_master_dev_handle_t s_aw, s_led, s_exp;
static bool s_end, s_paused;

static void light(int which) { w(s_led, 0x04, which); }

/* Waits, and sees to the buttons meanwhile. */
static void wait(int n)
{
    static bool was = true; /* held from before */
    for (int64_t until = esp_timer_get_time() + n * 1000LL; !s_end && (s_paused || esp_timer_get_time() < until);) {
        bool pad = (r1(s_exp, 0x00) & PADS) != PADS;
        if (pad && !was) {
            s_paused = !s_paused;
            printf("BENCH %s\n", s_paused ? "paused" : "goes");
            light(s_paused ? WHITE : OFF);
            until = esp_timer_get_time() + 500000;
        }
        was = pad;
        if (!gpio_get_level(TOP) || esp_timer_get_time() > LIMIT_US) s_end = true;
        vTaskDelay(pdMS_TO_TICKS(15));
    }
}

static void vibrate(int which, bool next)
{
    /* Now: per cent x 0.8 of 255, a sine at 0.8 of full. Next: per cent of 1.8 V, against 3.3 V. */
    int pct = next ? VIBE[which].next : VIBE[which].now, gain = next ? pct * 99 / 100 : pct * 80 / 100 * 255 / 100;
    float peak = next ? 127 : 101.6f;
    uint8_t chunk[64];
    int fill = 0, turn = 0;
    w(s_aw, 0x4F, next ? 0x04 : 0x24);
    w(s_aw, 0x4E, next ? 0x40 : 0x00);
    w(s_aw, 0x46, 0x02);
    w(s_aw, 0x07, gain);
    w(s_aw, 0x08, 0x01);
    w(s_aw, 0x09, 0x01);
    ms(1);
    for (int s = 0; s < VIBE[which].n; s++) {
        for (int left = VIBE[which].seg[s] * 12; left; left--) {
            chunk[fill++] = s & 1 ? 0 : (uint8_t)(int8_t)lroundf(peak * sinf(2 * (float)M_PI * (turn * 235 % 12000) / 12000));
            turn = s & 1 ? 0 : turn + 1;
            if (fill == 64 || (left == 1 && s == VIBE[which].n - 1)) {
                while (r1(s_aw, 0x01) & 0x08) vTaskDelay(1);
                put(s_aw, 0x32, chunk, fill);
                fill = 0;
            }
        }
    }
    for (int i = 0; i < 500 && (r1(s_aw, 0x3F) & 15) == 8; i++) vTaskDelay(1);
    w(s_aw, 0x09, 0x02);
    w(s_aw, 0x46, 0x42);
}

void feel(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw)
{
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x30, .scl_speed_hz = 400000};
    s_aw = aw;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_led));
    d.device_address = 0x20;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_exp));
    gpio_reset_pin(TOP); /* pulled up */
    gpio_set_direction(TOP, GPIO_MODE_INPUT); /* or it reads as pressed on a real one */
    w(s_led, 0x00, 0x18);
    for (int i = 0; i < 3; i++) w(s_led, 0x06 + i, 23); /* 3 mA each */
    light(WHITE);
    printf("BENCH ready: a button of the cross begins\n");
    s_paused = true;
    wait(0);
    while (!s_end) {
        for (int v = 0; v < 6 && !s_end; v++) {
            printf("BENCH %s\n", VIBE[v].name);
            for (int round = 0; round < 3 && !s_end; round++) {
                for (int next = 0; next < 2 && !s_end; next++) {
                    light(next ? GREEN : BLUE);
                    for (int i = 0; i < 2 && !s_end; i++) {
                        wait(350);
                        if (s_end) break;
                        light(next ? GREEN : BLUE);
                        vibrate(v, next);
                    }
                    wait(500);
                    light(OFF);
                    wait(400);
                }
            }
            wait(1000);
        }
    }
    light(OFF);
}
