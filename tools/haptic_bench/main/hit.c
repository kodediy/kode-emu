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

/* The pushes and the stop, into a wave: how many samples. */
int draw(int8_t *wave, float hz, float on, float stop)
{
    float half = RATE / hz / 2;
    int n = lroundf((on + ceilf(stop - 0.001f)) * half);
    for (int i = 0; i < n; i++) {
        float at = i / half - on; /* half cycles since the stop began */
        float force = at < 0 ? 1 : -(stop - floorf(at) < 1 ? stop - floorf(at) : 1);
        wave[i] = lroundf(127 * force * sinf((float)M_PI * i / half));
    }
    return n;
}

static int make(int8_t *wave, const hit_t *h)
{
    int n = draw(wave, h->hz, h->on, h->stop);
    memset(wave + n, 0, h->tail * RATE / 1000);
    return n + h->tail * RATE / 1000;
}

static void played(i2c_master_dev_handle_t aw, const hit_t *h, const int8_t *wave, int total)
{
    int sent = 0;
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
    int64_t last = 0; /* when the chip was last seen out of standby */
    uint32_t states = 0; /* and all it said it was in, a bit each */
    while (esp_timer_get_time() - t_ear < 134000) {
        int state = r1(aw, 0x3F) & 15;
        states |= 1 << state;
        if (state) last = esp_timer_get_time() - t0;
        vTaskDelay(1);
    }
    for (int i = 0; i < 300 && (r1(aw, 0x3F) & 15) == 8; i++) vTaskDelay(1);
    w(aw, 0x09, 0x02);
    w(aw, 0x46, 0x42);
    if (h->brk) w(aw, 0x50, 0x04);
    printf(" ear %lld states %lu busy %lld", t_ear - t0, (unsigned long)states, last);
    imu_tell();
    ms(250);
}

static void hit(i2c_master_dev_handle_t aw, const hit_t *h)
{
    static int8_t wave[4096];
    played(aw, h, wave, make(wave, h));
}

/* ---- kode-sdk's built-in vibrations, sample by sample as its driver makes them (kdrv_aw86233_push_fill):
 * each push in whole half cycles of 235 Hz, then 2/5 of it against, and the chip's brake at the end. */
static int half_at(int half) { return (half * RATE + 469) / 470; }

static int whole(int8_t *wave, const uint16_t *seg, int n, bool stops)
{
    int start = 0, end = 0;
    for (int s = 0; s < n; start += seg[s++] * RATE / 1000) {
        if (s & 1) continue;
        int h = (seg[s] * RATE / 1000 * 470 + RATE / 2) / RATE, fifths = !stops ? 0 : h * 2 < 20 ? h * 2 : 20;
        int len = half_at(h + (fifths + 4) / 5);
        for (int i = 0; i < len; i++) {
            int v = lroundf(127 * sinf(2 * (float)M_PI * (235 * i % RATE) / RATE));
            if (i >= half_at(h)) {
                int left = fifths - (i * 470 / RATE - h) * 5;
                v = left < 5 ? -v * left / 5 : -v;
            }
            wave[start + i] = v;
        }
        end = start + len;
    }
    return end;
}

void six(i2c_master_dev_handle_t aw)
{
    static const struct { const char *name; int n; uint16_t seg[5]; } VIBE[] = {
        {"click", 1, {12}}, {"tick", 1, {6}}, {"double", 3, {12, 73, 12}}, {"success", 3, {8, 87, 21}},
        {"warning", 3, {21, 129, 21}}, {"error", 5, {21, 59, 21, 59, 21}},
    };
    static int8_t wave[RATE * 300 / 1000];
    for (int again = 0; again < 6; again++)
        for (int v = 0; v < 6; v++)
            for (int brake = 1; brake >= 0; brake--) {
                memset(wave, 0, sizeof wave);
                int total = whole(wave, VIBE[v].seg, VIBE[v].n, brake);
                /* What it hears is 128 ms long: again, from later on, for a longer one. */
                for (int from = -8; from < total * 1000 / RATE + 60; from += 110)
                    played(aw, &(hit_t){VIBE[v].name, 235, 0, 0, PCT, 0, from, brake ? 8 : 0, 6, 8, 0x5A}, wave, total);
            }
}

/* ---- Any steps, as kode-sdk plays them: the gain is the strongest one's, and the wave is drawn against it. */
static void curve(i2c_master_dev_handle_t aw, const char *name, const char *which, const step_t *s, int n)
{
    static int8_t wave[RATE * 300 / 1000];
    step_t of[8];
    char what[32];
    int most = 0;
    for (int i = 0; i < n; i++) most = s[i].strength > most ? s[i].strength : most;
    for (int i = 0; i < n; i++) of[i] = (step_t){s[i].ms, s[i].strength * 100 / most, s[i].brake};
    memset(wave, 0, sizeof wave);
    int total = steps(wave, of, n);
    snprintf(what, sizeof what, "%s-%s", name, which);
    for (int from = -8; from < total * 1000 / RATE + 60; from += 110)
        played(aw, &(hit_t){what, 235, 0, 0, (PCT * most + 50) / 100, 0, from, lroundf(s[n - 1].brake * 0.08f), 6, 8, 0x5A}, wave, total);
}

void curves(i2c_master_dev_handle_t aw)
{
    static const struct { const char *name; uint8_t n; step_t s[6]; } ONE[] = {
        {"click", 1, {{12, 100, 100}}}, {"soft", 1, {{12, 40, 100}}}, {"half", 1, {{21, 100, 50}}}, {"free", 1, {{21, 60, 0}}},
        {"grows", 5, {{15, 20, 0}, {15, 40, 0}, {15, 60, 0}, {15, 80, 0}, {15, 100, 100}}},
        {"fades", 5, {{15, 100, 0}, {15, 80, 0}, {15, 60, 0}, {15, 40, 0}, {15, 20, 0}}},
    };
    for (int again = 0; again < 6; again++) {
        for (int v = 0; v < 5; v++)
            for (int finer = 0; finer < 2; finer++) curve(aw, FINER[v].name, finer ? "new" : "old", FINER[v].is[finer].s, FINER[v].is[finer].n);
        for (int v = 0; v < 6; v++) curve(aw, ONE[v].name, "one", ONE[v].s, ONE[v].n);
    }
}

/* ---- One push whose stop is as strong as ours (100), weaker, or none (0): the wave, and the chip's brake as much. */
int braked(int8_t *wave, int ms_on, int strength, int level)
{
    int n = whole(wave, (uint16_t[]){ms_on}, 1, level > 0);
    int push = half_at((ms_on * RATE / 1000 * 470 + RATE / 2) / RATE);
    for (int i = 0; i < n; i++) wave[i] = lroundf(wave[i] * strength / 100.0f * (i < push ? 1 : level / 100.0f));
    return n;
}

void levels(i2c_master_dev_handle_t aw)
{
    static const int push[][2] = {{21, 100}, {12, 100}, {12, 40}, {21, 40}, {60, 100}}, level[] = {0, 33, 66, 100};
    static int8_t wave[1200];
    for (int again = 0; again < 6; again++)
        for (int p = 0; p < 5; p++)
            for (int l = 0; l < 4; l++) {
                char what[24];
                int total = braked(wave, push[p][0], push[p][1], level[l]);
                snprintf(what, sizeof what, "%dms-%d%%-brake%d", push[p][0], push[p][1], level[l]);
                played(aw, &(hit_t){what, 235, 0, 0, PCT, 0, push[p][0] > 50 ? 40 : -8, lroundf(level[l] * 0.08f), 6, 8, 0x5A}, wave, total);
            }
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
    /* How hard, how short, and how much stop each wants: alone, and with the chip's own brake after it for what is
     * left. The reference again and again, because the table's hold on the Kode Dot changes. */
    static const float on[] = {2, 3, 4, 5, 6, 8}, stop[] = {0, 0.3f, 0.4f, 0.5f, 0.6f};
    for (int again = 0; again < 3; again++)
        for (int o = 0; o < 6; o++) {
            hit(aw, HIT("now", 235, 5.64f, 0, PCT, 0, -8));
            for (int s = 0; s < 5; s++) {
                hit(aw, HIT("grid", 240, on[o], on[o] * stop[s], PCT, 20, -8));
                if (s) hit(aw, HIT("grid", 248, on[o], on[o] * stop[s], PCT, 20, -8));
                hit(aw, &(hit_t){"own", 240, on[o], on[o] * stop[s], PCT, 0, -8, 8, 6, 8, 0x5A});
            }
        }
}
