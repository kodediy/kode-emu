/* SPDX-License-Identifier: MIT */
/* How short a single hit can be: some half cycles that push the motor, then
 * some against it, that stop it, all within its rated 1.8 V. The accelerometer
 * listens from just before. */
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "bench.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define RATE 12000
#define PCT 99 /* of the chip's gain: 1.8 V rms against its 3.3 V reference */

/* `on` half cycles at `hz`, then `stop` against them (the last one weaker, for a part of one), then `tail` ms of
 * nothing with the driver still holding the coil. It listens from `from` ms after the first sample.
 * With `brk`, the chip's own brake after it: BRK_GAIN, D2S_GAIN's code, BRK_TIME and DRV_WIDTH. */
typedef struct { const char *what; float hz, on, stop; int gain, tail, from; uint8_t brk, d2s, time, width; } hit_t;

#define HIT(...) &(hit_t){__VA_ARGS__, 0, 0, 0, 0} /* the brake off */

static int make(int8_t *wave, const hit_t *h)
{
    float half = RATE / h->hz / 2, whole = ceilf(h->stop - 0.001f);
    int n = lroundf((h->on + whole) * half);
    for (int i = 0; i < n; i++) {
        float at = i / half - h->on; /* half cycles since the stop began */
        float force = at < 0 ? 1 : -(h->stop - floorf(at) < 1 ? h->stop - floorf(at) : 1);
        wave[i] = lroundf(127 * force * sinf((float)M_PI * i / half));
    }
    memset(wave + n, 0, h->tail * RATE / 1000);
    return n + h->tail * RATE / 1000;
}

static void hit(i2c_master_dev_handle_t aw, const hit_t *h)
{
    static int8_t wave[4096];
    int total = make(wave, h), sent = 0;
    bool heard = false;
    int64_t t_ear = 0;
    printf("BENCH hit %s hz %.1f on %.2f stop %.2f gain %d tail %d from %d brk %d %d %d %d", h->what, h->hz, h->on, h->stop, h->gain,
           h->tail, h->from, h->brk, h->d2s, h->time, h->width);
    fflush(stdout);
    w(aw, 0x46, 0x02);
    w(aw, 0x07, h->gain);
    w(aw, 0x08, h->brk ? 0x05 : 0x01);
    if (h->brk) {
        w(aw, 0x1B, h->brk);
        w(aw, 0x50, h->d2s);
        w(aw, 0x20, h->time);
        w(aw, 0x19, h->width);
    }
    if (h->from < 0) {
        t_ear = imu_start();
        heard = true;
        while (esp_timer_get_time() - t_ear < -h->from * 1000) {}
    }
    w(aw, 0x09, 0x01);
    int64_t t0 = esp_timer_get_time();
    while (sent < total || !heard) {
        if (sent < total && !(r1(aw, 0x01) & 0x08)) {
            int n = total - sent > 64 ? 64 : total - sent;
            put(aw, 0x32, (uint8_t *)wave + sent, n);
            sent += n;
        } else if (sent < total && sent >= 128) {
            vTaskDelay(1);
        }
        if (!heard && esp_timer_get_time() - t0 >= h->from * 1000) { t_ear = imu_start(); heard = true; }
    }
    int64_t b0 = 0, b1 = 0; /* when the chip said it was braking */
    while (esp_timer_get_time() - t_ear < 134000) {
        if ((r1(aw, 0x3F) & 15) == 11) {
            b1 = esp_timer_get_time() - t0;
            if (!b0) b0 = b1;
        }
        vTaskDelay(1);
    }
    for (int i = 0; i < 300 && (r1(aw, 0x3F) & 15) == 8; i++) vTaskDelay(1);
    w(aw, 0x09, 0x02);
    w(aw, 0x46, 0x42);
    if (h->brk) w(aw, 0x50, 0x04);
    printf(" ear %lld braked %lld %lld", t_ear - t0, b0, b1);
    imu_tell();
    ms(250);
}

void hits(i2c_master_dev_handle_t aw)
{
    /* As it dies away by itself: with the driver holding the coil, and with it let go. */
    for (int i = 0; i < 4; i++) {
        hit(aw, HIT("held", 240, 60, 0, PCT, 200, 126));
        hit(aw, HIT("loose", 240, 60, 0, PCT, 0, 126));
    }
    /* kode-sdk's click, 12 ms: v0.1.6 (2.3 V on a full cell) and at the rated volts, near and later. */
    for (int i = 0; i < 4; i++) {
        for (int from = -8; from < 200; from += 110) {
            w(aw, 0x4F, 0x24);
            w(aw, 0x4E, 0x00);
            hit(aw, HIT("v016", 235, 5.64f, 0, 97, 0, from)); /* 122 x 101.6 / 127 */
            w(aw, 0x4F, 0x04);
            w(aw, 0x4E, 0x40);
            hit(aw, HIT("now", 235, 5.64f, 0, PCT, 0, from));
        }
    }
    /* The hits: how hard and how short, and how much stop each one wants. */
    static const float on[] = {1, 2, 3, 4, 6, 8, 12, 16}, stop[] = {0, 0.5f, 0.7f, 0.85f, 1, 1.15f};
    for (int again = 0; again < 3; again++)
        for (int o = 0; o < 8; o++)
            for (int s = 0; s < 6; s++) hit(aw, HIT("grid", 240, on[o], on[o] * stop[s], PCT, 20, -8));
    /* The chip's own brake, as it comes from a reset and with one thing changed at a time. */
    static const uint8_t own[][4] = {{8, 4, 8, 0x6A}, {8, 4, 8, 0x5A}, {8, 4, 8, 0x4A}, {4, 4, 8, 0x5A}, {15, 4, 8, 0x5A},
                                     {8, 2, 8, 0x5A}, {8, 5, 8, 0x5A}, {8, 6, 8, 0x5A}, {15, 6, 8, 0x5A}, {8, 7, 8, 0x5A},
                                     {8, 4, 20, 0x5A}, {8, 6, 20, 0x5A}};
    for (int again = 0; again < 3; again++)
        for (int o = 2; o <= 8; o += 2)
            for (int i = 0; i < 12; i++)
                hit(aw, &(hit_t){"own", 240, o, 0, PCT, 0, -8, own[i][0], own[i][1], own[i][2], own[i][3]});
    /* Does the exact frequency matter? */
    for (int again = 0; again < 3; again++)
        for (int hz = 225; hz <= 255; hz += 5)
            for (int o = 4; o <= 8; o += 4) hit(aw, HIT("tune", hz, o, o * 0.85f, PCT, 20, -8));
}
