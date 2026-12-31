/* SPDX-License-Identifier: MIT */
/* The Kode Dot's battery from full to flat, with the cable in: a slow discharge
 * by the P4's own work, stopped every few mAh to let the cell rest at no current.
 * Then it charges it again. The charger's EN_HIZ takes the board off the cable
 * (the USB data goes on), and charging off with the cable in is the rest.
 *
 * If this program hangs, the charger's own watchdog (160 s) undoes EN_HIZ and
 * charges again. Every reading is kept in RAM too: `d` says them all again. */
#include <inttypes.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "driver/usb_serial_jtag.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#ifdef BENCH_FAST /* for the emulator: the same road in minutes */
#define EVERY_S 1
#define REST_S 15
#define STEP_MAH 2.0f
#define LOW_STEP_MAH 1.0f
#else
#define EVERY_S 10
#define REST_S 300
#define STEP_MAH 50.0f
#define LOW_STEP_MAH 25.0f /* the curve falls fast from LOW_MAH on */
#endif
#define LOW_MAH 800.0f
#define STOP_MV 3300 /* where kodeOS turns off; the cell's own limit is 3000 */
#define MAX_H 16
#define KEPT 7000

#define SDA 4
#define SCL 5
#define SCREEN_RST 7
#define C5_EN 23

enum { CHARGE, REST, DRAIN, RECHARGE };
static const char NAME[] = "CRDG";
typedef struct {
    uint32_t t;
    uint16_t mv10; /* tenths of a mV */
    int16_t ma10;  /* tenths of a mA, out of the cell is above 0 */
    uint16_t mah10;
    uint8_t phase, ts, stat;
} reading_t;

static reading_t s_kept[KEPT];
static int s_n;
static float s_out; /* mAh taken out since full */
static i2c_master_dev_handle_t s_bq, s_cw, s_led;
static int s_errors, s_sign;
static volatile bool s_burn;

static bool rd(i2c_master_dev_handle_t d, uint8_t reg, uint8_t *b, int n)
{
    bool ok = i2c_master_transmit_receive(d, &reg, 1, b, n, 100) == ESP_OK;
    s_errors = ok ? 0 : s_errors + 1;
    return ok;
}
static bool wr(i2c_master_dev_handle_t d, uint8_t reg, uint8_t v)
{
    uint8_t b[] = {reg, v};
    return i2c_master_transmit(d, b, 2, 100) == ESP_OK;
}
/* The bits of `mask` in a charger's register, read back. */
static bool set(uint8_t reg, uint8_t mask, uint8_t v)
{
    uint8_t was, now;
    return rd(s_bq, reg, &was, 1) && wr(s_bq, reg, (was & ~mask) | v) && rd(s_bq, reg, &now, 1) &&
           (now & mask) == v;
}
static bool power(bool cable, bool charge)
{
    return set(0x03, 0x30, charge ? 0x10 : 0) && set(0x00, 0x80, cable ? 0 : 0x80);
}

/* What it spends the battery on: this, the C5 and the LED, white at 24 mA a
 * colour, its driver's most. About 165 mA in all. */
static void spend(bool on)
{
    static const uint8_t LED[][2] = {{0x00, 0x18}, {0x06, 191}, {0x07, 191}, {0x08, 191}, {0x04, 0x15}};
    gpio_set_level(C5_EN, on);
    if (on)
        for (int i = 0; i < 5; i++) wr(s_led, LED[i][0], LED[i][1]);
    else
        wr(s_led, 0x00, 0x07); /* a reset: off */
}

static void burn(void *arg)
{
    volatile float acc = 1;
    for (;;) {
#ifdef BENCH_FAST /* the emulated battery does not see this work, and the emulator does */
        s_burn = false;
#endif
        if (!s_burn) {
            vTaskDelay(pdMS_TO_TICKS(50));
            continue;
        }
        for (int64_t end = esp_timer_get_time() + 95000; esp_timer_get_time() < end;)
            for (int i = 0; i < 2000; i++) acc = acc * 1.0001f + 0.5f;
        if (acc > 1e30f) acc = 1;
        vTaskDelay(pdMS_TO_TICKS(5));
    }
}

static void say(int i)
{
    const reading_t *r = &s_kept[i];
    printf("B,%d,%" PRIu32 ",%c,%.1f,%.1f,%.1f,%.1f,0x%02x\n", i, r->t, NAME[r->phase], r->mv10 / 10.0,
           r->ma10 / 10.0, r->mah10 / 10.0, 21 + 0.465 * r->ts, r->stat);
}

/* The charger's watchdog at 160 s, the rest as in a new chip, and from zero again. */
static bool feed(void)
{
    uint8_t r3;
    return wr(s_bq, 0x07, 0xBD) && rd(s_bq, 0x03, &r3, 1) && wr(s_bq, 0x03, r3 | 0x40);
}

/* One reading, counted and kept. False if the chips do not answer. */
static bool look(int phase, reading_t *r)
{
    static int64_t last;
    uint8_t v[2], c[2], ts, stat;
    if (!feed() || !rd(s_cw, 0x02, v, 2) || !rd(s_cw, 0x0E, c, 2) || !rd(s_bq, 0x10, &ts, 1) || !rd(s_bq, 0x0B, &stat, 1))
        return false;
    set(0x02, 0x80, 0x80); /* the next temperature */
    int64_t now = esp_timer_get_time();
    float ma = (int16_t)(c[0] << 8 | c[1]) * 0.16f * (s_sign ? s_sign : 1);
    if (phase == DRAIN || phase == REST)
        s_out += last ? ma * (now - last) / 3.6e9f : 0;
    last = now;
    *r = (reading_t){now / 1000000, ((v[0] & 0x3F) << 8 | v[1]) * 3.125f, ma * 10,
                     s_out > 0 ? s_out * 10 : 0, phase, ts & 0x7F, stat};
    if (s_n < KEPT) {
        s_kept[s_n] = *r;
        say(s_n++);
    }
    return true;
}

/* A wait of `s` seconds, hearing the computer: `x` ends the discharge. */
static bool wait(int s)
{
    for (int64_t end = esp_timer_get_time() + s * 1000000LL; esp_timer_get_time() < end;) {
        uint8_t k;
        if (usb_serial_jtag_read_bytes(&k, 1, pdMS_TO_TICKS(200)) == 1) {
            if (k == 'x') return false;
            if (k == 'd')
                for (int i = 0; i < s_n; i++) {
                    say(i);
                    if (i % 20 == 19) vTaskDelay(pdMS_TO_TICKS(10));
                }
        }
    }
    return true;
}

static bool cool(const reading_t *r)
{
    return r->ts >= 53 && r->ts <= 101; /* 45.6 and 68 % of REGN: 45 and 10 C, as its maker has it charged */
}

/* Looks for `s` seconds. NULL if all is well, or why the discharge ends. */
static const char *spell(int phase, int s, float until, reading_t *r)
{
    static int low;
    for (int64_t end = esp_timer_get_time() + s * 1000000LL; esp_timer_get_time() < end && s_out < until;) {
        if (!wait(EVERY_S)) return "asked from the computer";
        if (!look(phase, r)) {
            if (s_errors > 5) return "the chips do not answer";
            continue;
        }
        if (phase == REST && !cool(r)) return "the cell's temperature"; /* TS says nothing with EN_HIZ on */
        if (esp_timer_get_time() > MAX_H * 3600000000LL) return "too long";
        uint8_t r0;
        if (rd(s_bq, 0x00, &r0, 1) && (r0 >> 7) != (phase == DRAIN)) return "the charger changed on its own";
        if (phase == DRAIN) {
            low = r->mv10 < STOP_MV * 10 ? low + 1 : 0;
            if (low >= 3 || r->mv10 < (STOP_MV - 100) * 10) return "flat";
        }
    }
    return NULL;
}

static void charge(int phase, reading_t *r)
{
    s_burn = false;
    spend(false);
    while (!power(true, true)) vTaskDelay(pdMS_TO_TICKS(1000)); /* or its watchdog does it */
    int out = 0;
    for (;;) {
        wait(EVERY_S * 3);
        if (!look(phase, r)) continue;
        int chrg = r->stat >> 3 & 3;
        if (chrg == 3) return;
#ifdef BENCH_FAST
        static int looks;
        if (++looks > 10) return;
#endif
        out = (r->stat & 4) ? 0 : out + 1;
        if (out > 20 && r->mv10 < 34000) {
            printf("# flat and with no cable: off. Plug it in to use it.\n");
            vTaskDelay(pdMS_TO_TICKS(500));
            set(0x09, 0x20, 0x20);
        }
    }
}

#ifdef BENCH_IDLE
/* What the board takes at rest, screen off, and with this bench's own work. */
static const char *idle(void)
{
    static const struct { const char *name; bool c5, work; } STATE[] = {
        {"C5 off", false, false}, {"C5 on", true, false}, {"C5 off, both cores at work", false, true}};
    if (!power(false, false)) return "EN_HIZ does not hold";
    for (int i = 0; i < 3; i++) {
        gpio_set_level(C5_EN, STATE[i].c5);
        s_burn = STATE[i].work;
        feed();
        wait(BENCH_IDLE);
        float sum = 0, low = 1e9f, high = 0;
        uint8_t c[2], v[2], n = 0;
        for (; n < 40 && rd(s_cw, 0x0E, c, 2) && rd(s_cw, 0x02, v, 2); n++) {
            float ma = fabsf((int16_t)(c[0] << 8 | c[1]) * 0.16f);
            sum += ma;
            low = fminf(low, ma);
            high = fmaxf(high, ma);
            feed();
            wait(1);
        }
        uint8_t r0;
        if (!n || !rd(s_bq, 0x00, &r0, 1) || !(r0 & 0x80)) return "EN_HIZ did not hold";
        printf("# %s: %.1f mA (from %.1f to %.1f, %d readings), %.0f mV\n", STATE[i].name, sum / n, low, high, n,
               ((v[0] & 0x3F) << 8 | v[1]) * 0.3125);
    }
    s_burn = false;
    return power(true, true) ? NULL : "the charger takes no writes";
}
#endif

static const char *start(void)
{
    const gpio_config_t low = {.pin_bit_mask = 1ULL << C5_EN | 1ULL << SCREEN_RST, .mode = GPIO_MODE_OUTPUT};
    gpio_config(&low);
    gpio_set_level(C5_EN, 0);
    gpio_set_level(SCREEN_RST, 0);
    i2c_master_bus_handle_t bus;
    const i2c_master_bus_config_t bc = {.i2c_port = 0, .sda_io_num = SDA, .scl_io_num = SCL,
        .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    ESP_ERROR_CHECK(i2c_new_master_bus(&bc, &bus));
    i2c_device_config_t dc = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .scl_speed_hz = 100000};
    i2c_master_dev_handle_t pins;
    dc.device_address = 0x6B; ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &dc, &s_bq));
    dc.device_address = 0x64; ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &dc, &s_cw));
    dc.device_address = 0x30; ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &dc, &s_led));
    dc.device_address = 0x20; ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &dc, &pins));
    uint8_t b;
    spend(false);
    if (rd(pins, 0x01, &b, 1)) wr(pins, 0x01, b & 0x7F);       /* the screen's supply */

    if (!rd(s_cw, 0x00, &b, 1) || b != 0xA0) return "no gauge: is the battery in?";
    if (!rd(s_bq, 0x14, &b, 1) || (b & 0x38) != 0) return "no charger";
    if (!rd(s_cw, 0x08, &b, 1)) return "no gauge";
    if (b) {
        wr(s_cw, 0x08, 0x30);
        vTaskDelay(pdMS_TO_TICKS(30));
        wr(s_cw, 0x08, 0x00);
    }
    /* kodeOS's own charge: 512 mA to 4.192 V, 64 mA to begin and to end; no 5 V out. */
    if (!set(0x04, 0x7F, 8) || !set(0x05, 0xFF, 0x00) || !set(0x06, 0xFC, 22 << 2)) return "the charger takes no writes";
    set(0x02, 0xC0, 0x80);
    vTaskDelay(pdMS_TO_TICKS(1500));
    if (!rd(s_bq, 0x0B, &b, 1) || !(b & 4)) return "no cable";
    return NULL;
}

void app_main(void)
{
    usb_serial_jtag_driver_config_t uc = {.tx_buffer_size = 4096, .rx_buffer_size = 256};
    usb_serial_jtag_driver_install(&uc);
    vTaskDelay(pdMS_TO_TICKS(1500));
    const char *why = start();
    if (why) goto out;
    for (int i = 0; i < 2; i++) xTaskCreatePinnedToCore(burn, "burn", 4096, NULL, 1, NULL, i);

    reading_t r = {0};
#ifdef BENCH_IDLE
    why = idle();
    goto out;
#endif
    printf("# n, s, phase (C charge, R rest, D discharge, G charge again), mV, mA out, mAh out, TS %%, REG0B\n");
#ifndef BENCH_FAST
    printf("# charging it full first\n");
    charge(CHARGE, &r);
#endif
    /* Which way the gauge counts depends on the board: ask it. */
    if (!power(false, false)) { why = "EN_HIZ does not hold"; goto out; }
    s_burn = true;
    spend(true);
    wait(2 * EVERY_S);
    uint8_t c[2];
    if (!rd(s_cw, 0x0E, c, 2)) { why = "no gauge"; goto out; }
    float ma = (int16_t)(c[0] << 8 | c[1]) * 0.16f;
    if (fabsf(ma) < 20) { why = "it does not run from the battery"; goto out; }
    s_sign = ma > 0 ? 1 : -1;
    printf("# from the battery at %.0f mA: about %.1f h to flat, and 3 more to charge\n", fabsf(ma),
           1000 / fabsf(ma) + 24 * REST_S / 3600.0);

    for (float next = 0; !why;) {
        s_burn = false;
        if (!power(true, false)) { why = "the charger takes no writes"; break; }
        why = spell(REST, REST_S, 1e9f, &r);
        if (why) break;
        next = s_out + (s_out < LOW_MAH ? STEP_MAH : LOW_STEP_MAH);
        if (!power(false, false)) { why = "the charger takes no writes"; break; }
        s_burn = true;
        why = spell(DRAIN, 24 * 3600, next, &r);
    }
    s_burn = false;
    printf("# end of the discharge: %s, %.1f mAh out\n", why, s_out);
    /* The last rest, with no charge: the cell's voltage at the very end. */
    if (power(true, false)) spell(REST, REST_S, 1e9f, &r);
    charge(RECHARGE, &r);
    why = NULL;
out:
    if (why) {
        if (s_led) spend(false);
        printf("# not measured: %s\n", why);
        if (s_bq) power(true, true);
    }
    for (;;) {
        printf("BENCH done\n");
        wait(10);
        if (s_bq) look(RECHARGE, &(reading_t){0});
    }
}
