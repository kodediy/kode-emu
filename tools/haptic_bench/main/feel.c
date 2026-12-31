/* SPDX-License-Identifier: MIT */
/* Each built-in vibration of kode-sdk, twice at the motor's rated volts as they
 * are (blue light), twice made of hits that stop (green), three times over, then
 * the next one, for ever. It waits for a button of the cross to begin; one pauses
 * and goes on; the top one ends. */
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "bench.h"
#include "driver/gpio.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define TOP 35
#define PADS 0x1E /* of the expander, low when pressed */
#define LIMIT_US (30 * 60 * 1000000LL)
enum { OFF, GREEN, BLUE = 4, WHITE = 21 };

#define BEST_HZ 245 /* the motor's best, as measured */
#define RATED 99 /* of the gain, 1.8 V rms against the 3.3 V reference */

/* Now: on and off in ms. Next: half cycles that push, then some that stop, from a time in ms. */
typedef struct { uint16_t at; float on, stop; } push_t;
static const struct { const char *name; uint8_t n, pct; uint16_t seg[5]; uint8_t hits; push_t hit[3]; } VIBE[] = {
    {"tick", 1, 80, {6}, 1, {{0, 3, 1.5f}}},
    {"click", 1, 100, {12}, 1, {{0, 6, 2.4f}}},
    {"double", 3, 100, {12, 80, 12}, 2, {{0, 6, 2.4f}, {85, 6, 2.4f}}},
    {"success", 3, 100, {20, 60, 40}, 2, {{0, 4, 2}, {95, 10, 4}}},
    {"warning", 5, 100, {40, 80, 40, 80, 40}, 2, {{0, 10, 4}, {150, 10, 4}}},
    {"error", 5, 100, {60, 60, 60, 60, 120}, 3, {{0, 10, 4}, {80, 10, 4}, {160, 10, 4}}},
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
    static int8_t wave[12 * 400];
    int total = 0;
    memset(wave, 0, sizeof wave);
    if (next) {
        for (int h = 0; h < VIBE[which].hits; h++) {
            const push_t *p = &VIBE[which].hit[h];
            total = p->at * 12 + draw(wave + p->at * 12, BEST_HZ, p->on, p->stop);
        }
    } else {
        for (int s = 0; s < VIBE[which].n; s++) {
            int n = VIBE[which].seg[s] * 12;
            for (int i = 0; i < n && !(s & 1); i++)
                wave[total + i] = lroundf(127 * sinf(2 * (float)M_PI * (i * 235 % 12000) / 12000));
            total += n;
        }
    }
    w(s_aw, 0x4F, 0x04);
    w(s_aw, 0x4E, 0x40);
    w(s_aw, 0x46, 0x02);
    w(s_aw, 0x07, next ? RATED : VIBE[which].pct * RATED / 100);
    w(s_aw, 0x1B, 8); /* the chip's own brake, for what the stop leaves */
    w(s_aw, 0x50, 6);
    w(s_aw, 0x20, 8);
    w(s_aw, 0x19, 0x5A);
    w(s_aw, 0x08, next ? 0x05 : 0x01);
    w(s_aw, 0x09, 0x01);
    ms(1);
    for (int sent = 0; sent < total;) {
        int n = total - sent > 64 ? 64 : total - sent;
        while (r1(s_aw, 0x01) & 0x08) vTaskDelay(1);
        put(s_aw, 0x32, (uint8_t *)wave + sent, n);
        sent += n;
    }
    for (int i = 0; i < 500 && (r1(s_aw, 0x3F) & 15); i++) vTaskDelay(1);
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
