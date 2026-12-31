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
#define PADS 0x1A /* of the expander, low when pressed; the left one is left out, it is loose on the Kode Dot at hand */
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

static void send(const int8_t *wave, int total, int gain, int brk)
{
    w(s_aw, 0x4F, 0x04);
    w(s_aw, 0x4E, 0x40);
    w(s_aw, 0x46, 0x02);
    w(s_aw, 0x07, gain);
    w(s_aw, 0x1B, brk); /* the chip's own brake, for what the stop leaves */
    w(s_aw, 0x50, 6);
    w(s_aw, 0x20, 8);
    w(s_aw, 0x19, 0x5A);
    w(s_aw, 0x08, brk ? 0x05 : 0x01);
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
    send(wave, total, next ? RATED : VIBE[which].pct * RATED / 100, next ? 8 : 0);
}

static void parts(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw)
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
}

void feel(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw)
{
    parts(bus, aw);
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

/* A strong push and a soft one, each with none of our brake (red), a third (yellow), two thirds (blue) and all (green).
 * The top button plays the next one, a button of the cross the same again; holding the top one ends it. */
void feel_levels(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw)
{
    static const struct { int ms_on, strength; } PUSH[] = {{21, 100}, {12, 40}};
    static const struct { int level, light; } LEVEL[] = {{0, 16}, {33, 17}, {66, BLUE}, {100, GREEN}};
    static int8_t wave[600];
    int at = -1, held = 0;
    bool was = true;
    parts(bus, aw);
    printf("BENCH ready: the top button plays the next one\n");
    for (int64_t end = esp_timer_get_time() + LIMIT_US; esp_timer_get_time() < end && held < 100; vTaskDelay(pdMS_TO_TICKS(15))) {
        bool top = !gpio_get_level(TOP), pad = (r1(s_exp, 0x00) & PADS) != PADS, now = (top || pad) && !was;
        was = top || pad;
        held = top ? held + 1 : 0;
        if (!now || (at < 0 && !top)) continue;
        if (top) at = (at + 1) % 8;
        light(LEVEL[at % 4].light);
        ms(250); /* away from the button's own click */
        int total = braked(wave, PUSH[at / 4].ms_on, PUSH[at / 4].strength, LEVEL[at % 4].level);
        printf("BENCH %s, brake %d %%\n", at / 4 ? "soft" : "strong", LEVEL[at % 4].level);
        for (int i = 0; i < 3; i++) {
            send(wave, total, RATED, lroundf(LEVEL[at % 4].level * 0.08f));
            ms(500);
        }
    }
    light(OFF);
}

/* kode-sdk's steps: ms, strength and brake, 0 to 100. Those with no silence between them are one sine; the brake
 * is the last one's, drawn as kdrv_aw86233_steps_fill() does. */
typedef struct { uint8_t ms, strength, brake; } step_t;

static int steps(int8_t *wave, const step_t *s, int n)
{
    int total = 0;
    for (int i = 0; i < n;) {
        if (!s[i].strength) {
            total += s[i++].ms * 12;
            continue;
        }
        int on = 0, given = 0, last = i;
        for (int k = i; k < n && s[k].strength; last = k++) {
            for (int j = 0; j < s[k].ms * 12; j++, on++)
                wave[total + on] = lroundf(1.27f * s[k].strength * sinf(2 * (float)M_PI * (on * 235 % 12000) / 12000));
            given += s[k].ms * 12 * s[k].strength;
        }
        if (s[last].brake) {
            int half = (on * 470 + 6000) / 12000, felt = (given / s[last].strength * 470 + 6000) / 12000;
            half = half ? half : 1;
            int fifths = 2 * (felt ? felt : 1) > 20 ? 20 : 2 * (felt ? felt : 1);
            int end = (half * 12000 + 469) / 470, len = ((half + (fifths + 4) / 5) * 12000 + 469) / 470;
            for (int j = end < on ? end : on; j < len; j++) {
                int left = fifths - (j * 470 / 12000 - half) * 5;
                float level = j < end ? s[last].strength : -s[last].strength * s[last].brake / 100.0f * (left < 5 ? left / 5.0f : 1);
                wave[total + j] = lroundf(1.27f * level * sinf(2 * (float)M_PI * (j * 235 % 12000) / 12000));
            }
            if (last == n - 1) on = len;
        }
        total += on;
        i = last + 1;
    }
    return total;
}

/* Each built-in vibration as kode-sdk has it (blue) and drawn finer (green). The top button plays the pair of the
 * next one, a button of the cross the same pair again; holding the top one ends it. */
void feel_finer(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw)
{
    static const struct { const char *name; struct { uint8_t n; step_t s[8]; } is[2]; } V[] = {
        {"tick", {{1, {{6, 100, 100}}}, {1, {{6, 60, 100}}}}},
        {"double", {{3, {{12, 100, 100}, {73, 0, 0}, {12, 100, 100}}}, {3, {{12, 100, 100}, {60, 0, 0}, {10, 70, 100}}}}},
        {"success", {{3, {{8, 100, 100}, {87, 0, 0}, {21, 100, 100}}},
                     {5, {{8, 60, 100}, {80, 0, 0}, {10, 40, 0}, {10, 70, 0}, {16, 100, 50}}}}},
        {"warning", {{3, {{21, 100, 100}, {129, 0, 0}, {21, 100, 100}}},
                     {7, {{21, 100, 100}, {110, 0, 0}, {20, 100, 0}, {10, 80, 0}, {10, 60, 0}, {10, 40, 0}, {10, 20, 0}}}}},
        {"error", {{5, {{21, 100, 100}, {59, 0, 0}, {21, 100, 100}, {59, 0, 0}, {21, 100, 100}}},
                   {5, {{21, 100, 100}, {45, 0, 0}, {21, 100, 100}, {45, 0, 0}, {42, 100, 100}}}}},
    };
    static int8_t wave[12 * 300];
    int at = -1, held = 0;
    bool was = true;
    parts(bus, aw);
    printf("BENCH ready: the top button plays the next pair\n");
    for (int64_t end = esp_timer_get_time() + LIMIT_US; esp_timer_get_time() < end && held < 100; vTaskDelay(pdMS_TO_TICKS(15))) {
        bool top = !gpio_get_level(TOP), pad = (r1(s_exp, 0x00) & PADS) != PADS, now = (top || pad) && !was;
        was = top || pad;
        held = top ? held + 1 : 0;
        if (!now || (at < 0 && !top)) continue;
        if (top) at = (at + 1) % 5;
        ms(250); /* away from the button's own click */
        for (int finer = 0; finer < 2; finer++) {
            const step_t *s = V[at].is[finer].s;
            int n = V[at].is[finer].n;
            memset(wave, 0, sizeof wave);
            int total = steps(wave, s, n);
            printf("BENCH %s, %s, %d samples\n", V[at].name, finer ? "finer" : "as it is", total);
            light(finer ? GREEN : BLUE);
            for (int i = 0; i < 2; i++) {
                send(wave, total, RATED, lroundf(s[n - 1].brake * 0.08f));
                ms(500);
            }
            light(OFF);
            ms(300);
        }
    }
    light(OFF);
}
