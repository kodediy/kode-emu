/* SPDX-License-Identifier: MIT */
/* How many volts the haptic driver gives its motor, with no oscilloscope.
 *
 * The AW86233 cannot give more than its supply, which it measures itself. So
 * its scale shows in where the vibration stops growing with the gain: there a
 * sample's peak is the supply. Narrow pulses reach that point with little
 * power (0.41 of the supply at most, rms, whatever the scale is), so the motor
 * stays within its 1.9 V. The accelerometer listens, 128 ms a burst. */
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "bench.h"
#include "driver/i2c_master.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define RATE 12000
#define BURST_MS 280
#define SETTLE_MS 125
#define WINDOW_MS 140 /* the accelerometer's 128 samples, and some room */

static i2c_master_dev_handle_t s_aw, s_imu;
static int s_failed;

void put(i2c_master_dev_handle_t d, uint8_t r, const uint8_t *v, size_t n)
{
    uint8_t b[65] = {r};
    memcpy(b + 1, v, n);
    if (i2c_master_transmit(d, b, n + 1, 100) != ESP_OK) s_failed++;
}
void w(i2c_master_dev_handle_t d, uint8_t r, uint8_t v) { put(d, r, &v, 1); }
static void rd(i2c_master_dev_handle_t d, uint8_t r, uint8_t *v, size_t n)
{
    memset(v, 0, n);
    if (i2c_master_transmit_receive(d, &r, 1, v, n, 100) != ESP_OK) s_failed++;
}
uint8_t r1(i2c_master_dev_handle_t d, uint8_t r) { uint8_t v; rd(d, r, &v, 1); return v; }
void ms(int n) { vTaskDelay(pdMS_TO_TICKS(n) + 1); }

/* ---- What the driver measures: its supply and the coil. */
static int detect(uint8_t cfg2)
{
    w(s_aw, 0x46, 0x02);
    w(s_aw, 0x45, 0x77);
    w(s_aw, 0x50, cfg2);
    w(s_aw, 0x4F, 0x25);
    ms(3);
    w(s_aw, 0x4F, 0x24);
    w(s_aw, 0x45, 0x73);
    int code = (r1(s_aw, 0x51) & 3) << 8 | r1(s_aw, 0x52);
    w(s_aw, 0x50, 0x04);
    return code;
}
/* Its own correction for the supply: as if this were 3.3 V (0), 4.0 (2), 4.5 (4), 5.5 (7), or none (-1). */
static void steady(int ref)
{
    w(s_aw, 0x4F, ref < 0 ? 0x24 : ref << 4 | 0x04);
    w(s_aw, 0x4E, ref < 0 ? 0x00 : 0x40);
}
static void supply(void)
{
    int v = 0, r = 0;
    for (int i = 0; i < 8; i++) { v += detect(0x00); r += detect(3 << 3 | 5); }
    printf("BENCH supply %.0f mV  coil %.2f ohm\n", v / 8.0 * 6100 / 1023, r / 8.0 * 610 / 1023 / 10);
}

/* ---- The accelerometer: +-8 g, 1000 Hz, no filter, its FIFO filled once. */
static void imu_cmd(uint8_t c)
{
    w(s_imu, 0x0A, c);
    for (int i = 0; i < 100 && !(r1(s_imu, 0x2D) & 0x80); i++) {}
    w(s_imu, 0x0A, 0);
    for (int i = 0; i < 100 && (r1(s_imu, 0x2D) & 0x80); i++) {}
}
int64_t imu_start(void)
{
    w(s_imu, 0x14, 0x00);
    w(s_imu, 0x02, 0x58);
    imu_cmd(0x04);
    w(s_imu, 0x14, 0x0D);
    return esp_timer_get_time();
}
void imu_tell(void)
{
    static uint8_t raw[128 * 6];
    uint8_t c[2];
    rd(s_imu, 0x15, c, 2);
    int n = ((c[1] & 3) << 8 | c[0]) / 3;
    if (n > 128) n = 128;
    imu_cmd(0x05);
    w(s_imu, 0x02, 0x18);
    for (int i = 0; i < n; i += 32) rd(s_imu, 0x17, raw + i * 6, (n - i > 32 ? 32 : n - i) * 6);
    w(s_imu, 0x14, 0x00);
    printf(" n %d ", n);
    for (int i = 0; i < n * 6; i++) printf("%02x", raw[i]);
    printf("\n");
}

/* ---- A burst: one period of a wave, again and again, at a gain. */
typedef struct { const char *what; int period, gain, peak, wide; } burst_t; /* wide 0: a sine */

static void play(const burst_t *b)
{
    static int8_t wave[128];
    static uint8_t chunk[64];
    double sum = 0;
    for (int i = 0; i < b->period; i++) {
        int half = b->period / 2;
        if (!b->wide) wave[i] = lround(b->peak * sin(2 * M_PI * i / b->period));
        else wave[i] = i < b->wide ? b->peak : i >= half && i < half + b->wide ? -b->peak : 0;
        double v = fmin(1.0, fabs(wave[i] / 128.0 * b->gain / 128.0));
        sum += v * v;
    }
    /* By the data sheet's scale. Under any other one it is less, but for a clipped wave. */
    printf("BENCH burst %s period %d gain %d peak %d wide %d rms %.3f", b->what, b->period, b->gain, b->peak, b->wide,
           sqrt(sum / b->period));
    fflush(stdout);
    w(s_aw, 0x46, 0x02);
    w(s_aw, 0x07, b->gain);
    w(s_aw, 0x08, 0x01);
    w(s_aw, 0x09, 0x01);
    ms(1);
    int state = r1(s_aw, 0x3F) & 15, sent = 0, total = RATE * BURST_MS / 1000 / b->period * b->period;
    bool heard = false, dry = false;
    int64_t t0 = esp_timer_get_time();
    while (sent < total) {
        if (!(r1(s_aw, 0x01) & 0x08)) {
            int n = total - sent > 64 ? 64 : total - sent;
            for (int i = 0; i < n; i++) chunk[i] = wave[(sent + i) % b->period];
            put(s_aw, 0x32, chunk, n);
            sent += n;
        } else {
            vTaskDelay(1);
        }
        if (!heard && esp_timer_get_time() - t0 > SETTLE_MS * 1000) { imu_start(); heard = true; }
        if (sent < total && (r1(s_aw, 0x3F) & 15) != 8) { dry = true; break; }
    }
    while (esp_timer_get_time() - t0 < (SETTLE_MS + WINDOW_MS) * 1000) vTaskDelay(1);
    for (int i = 0; i < 300 && (r1(s_aw, 0x3F) & 15) == 8; i++) vTaskDelay(1);
    w(s_aw, 0x09, 0x02);
    w(s_aw, 0x46, 0x42);
    printf(" state %d%s%s", state, dry ? " DRY" : "", heard ? "" : " UNHEARD");
    imu_tell();
    ms(700);
}
static void sweep(const char *what, int period, int peak, int wide, const int *gain, int n)
{
    for (int i = 0; i < n; i++) play(&(burst_t){what, period, gain[i], peak, wide});
    for (int i = n - 1; i >= 0; i--) play(&(burst_t){what, period, gain[i], peak, wide});
}
#define SWEEP(what, period, peak, wide, ...) \
    do { static const int g[] = {__VA_ARGS__}; sweep(what, period, peak, wide, g, sizeof g / sizeof *g); } while (0)

void app_main(void)
{
    ms(4000); /* for run.py to be listening */
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x5A, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_aw));
    d.device_address = 0x6A;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_imu));

    w(s_aw, 0x00, 0xAA);
    ms(5);
    int id = r1(s_aw, 0x57) << 8 | r1(s_aw, 0x69), who = r1(s_imu, 0x00);
    printf("BENCH driver 0x%04x  accelerometer 0x%02x\n", id, who);
#ifdef HAPTIC_FINER
    if (id >> 8 == 0x23) feel_finer(bus, s_aw);
#elif defined HAPTIC_LEVELS_FEEL
    if (id >> 8 == 0x23) feel_levels(bus, s_aw);
#elif defined HAPTIC_FEEL
    if (id >> 8 == 0x23) feel(bus, s_aw);
#else
    if (id >> 8 == 0x23 && who == 0x05) {
        w(s_imu, 0x08, 0x00);
        w(s_imu, 0x02, 0x58);
        w(s_imu, 0x03, 0x23);
        w(s_imu, 0x06, 0x00);
        w(s_imu, 0x09, 0x80);
        w(s_imu, 0x08, 0x01);
        ms(50);
        supply();
#ifdef HAPTIC_HITS
        steady(0);
        hits(s_aw);
#elif defined HAPTIC_LEVELS
        steady(0);
        levels(s_aw);
        steady(-1);
#elif defined HAPTIC_SIX
        steady(0);
        six(s_aw);
        steady(-1);
#elif defined HAPTIC_CURVES
        steady(0);
        curves(s_aw);
        steady(-1);
#else
        play(&(burst_t){"still", 51, 0, 127, 3});
        /* Where the motor answers best, softly. */
        for (int p = 45; p <= 58; p++) play(&(burst_t){"tune", p, 0x20, 101, 0});
        supply();
        /* The scale: with the full sample, with half of it, and away from the motor's best. */
        SWEEP("scale", 51, 127, 3, 32, 64, 80, 96, 112, 128, 144, 160, 192, 224, 255);
        SWEEP("half", 51, 64, 3, 128, 192, 255);
        SWEEP("away", 60, 127, 3, 64, 96, 128, 160, 192, 255);
        supply();
        /* The volts: against its references, the supply is where the shake is cut. */
        SWEEP("raw", 60, 127, 5, 64, 96, 128, 160);
        steady(0);
        SWEEP("ref3.3", 60, 127, 5, 64, 96, 128, 160);
        steady(2);
        SWEEP("ref4.0", 60, 127, 5, 64, 96, 128, 160);
        steady(4);
        SWEEP("ref4.5", 60, 127, 5, 64, 96, 128, 160);
        steady(7);
        SWEEP("ref5.5", 60, 127, 5, 48, 64, 80, 96, 112, 128, 160);
        steady(-1);
        supply();
        /* As kode-sdk plays its 10, 25, 40, 50 and 60 %. */
        SWEEP("sdk", 51, 101, 0, 25, 63, 102, 127, 153);
        /* The motor's rated 1.8 V, by the correction. */
        steady(0);
        SWEEP("rated", 51, 127, 0, 25, 50, 74, 99);
        steady(-1);
#endif
        supply();
        w(s_aw, 0x00, 0xAA);
        ms(5);
        w(s_aw, 0x46, 0x42);
        w(s_imu, 0x08, 0x00);
    }
#endif
    printf("BENCH failed reads and writes: %d\nBENCH done\n", s_failed);
}
