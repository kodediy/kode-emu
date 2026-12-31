/* SPDX-License-Identifier: MIT */
/* What the Kode Dot's motion sensor and compass say at rest and as it is turned
 * by hand: their noise, their offsets and the field of the board itself.
 *
 * On a table first, some 40 s, with no light. Then a green light waits for the top
 * button, and goes brighter while the Kode Dot is to be turned every way. Raw counts go out, for read.py. */
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define TURN_S 40
#define WAIT_S 240 /* for the button */
#define TOP 35
enum { OFF, GREEN };

static i2c_master_dev_handle_t s_imu, s_mag, s_led, s_aw;
static int s_failed;

static void w(i2c_master_dev_handle_t d, uint8_t r, uint8_t v)
{
    uint8_t b[2] = {r, v};
    if (i2c_master_transmit(d, b, 2, 100) != ESP_OK) s_failed++;
}
static void rd(i2c_master_dev_handle_t d, uint8_t r, uint8_t *v, size_t n)
{
    memset(v, 0, n);
    if (i2c_master_transmit_receive(d, &r, 1, v, n, 100) != ESP_OK) s_failed++;
}
static uint8_t r1(i2c_master_dev_handle_t d, uint8_t r) { uint8_t v; rd(d, r, &v, 1); return v; }
static void ms(int n) { vTaskDelay(pdMS_TO_TICKS(n) + 1); }
static void hex(const uint8_t *v, int n) { while (n--) printf("%02x", *v++); }

static void light(uint8_t which, uint8_t current)
{
    for (int i = 0; i < 3; i++) w(s_led, 0x06 + i, current);
    w(s_led, 0x04, which);
}

static void imu_cmd(uint8_t c)
{
    w(s_imu, 0x0A, c);
    for (int i = 0; i < 200 && !(r1(s_imu, 0x2D) & 0x80); i++) {}
    w(s_imu, 0x0A, 0);
    for (int i = 0; i < 200 && (r1(s_imu, 0x2D) & 0x80); i++) {}
}
/* Its rate, range and filter; both sensors on, little endian. */
static void imu_set(uint8_t accel, uint8_t gyro, uint8_t filter)
{
    w(s_imu, 0x08, 0x00);
    w(s_imu, 0x02, 0x40);
    w(s_imu, 0x03, accel);
    w(s_imu, 0x04, gyro);
    w(s_imu, 0x06, filter);
    w(s_imu, 0x09, 0x80);
    w(s_imu, 0x08, 0x03);
    ms(400);
}
/* So many times its FIFO, of 128 samples of both. */
static void imu_still(const char *what, uint8_t accel, uint8_t gyro, uint8_t filter, int rounds)
{
    static uint8_t raw[128 * 12];
    imu_set(accel, gyro, filter);
    for (int k = 0; k < rounds; k++) {
        w(s_imu, 0x14, 0x00);
        imu_cmd(0x04);
        w(s_imu, 0x14, 0x0D);
        int64_t t0 = esp_timer_get_time(), full = 0;
        while (esp_timer_get_time() - t0 < 3000000) {
            if (r1(s_imu, 0x16) & 0x80) { full = esp_timer_get_time() - t0; break; }
            vTaskDelay(1);
        }
        uint8_t c[2];
        rd(s_imu, 0x15, c, 2);
        int n = ((c[1] & 3) << 8 | c[0]) * 2 / 12;
        if (n > 128) n = 128;
        imu_cmd(0x05);
        for (int i = 0; i < n; i += 16) rd(s_imu, 0x17, raw + i * 12, (n - i > 16 ? 16 : n - i) * 12);
        w(s_imu, 0x14, 0x00);
        printf("BENCH imu %s ctrl2 %02x ctrl3 %02x ctrl5 %02x us %lld n %d ", what, accel, gyro, filter, full, n);
        hex(raw, n * 12);
        printf("\n");
    }
    uint8_t t[2];
    rd(s_imu, 0x33, t, 2);
    printf("BENCH temperature %.2f C\n", (int16_t)(t[1] << 8 | t[0]) / 256.0);
}

static void mag_set(uint8_t ctrl1, uint8_t ctrl2)
{
    w(s_mag, 0x0A, 0x00);
    ms(5);
    w(s_mag, 0x29, 0x06);
    w(s_mag, 0x0B, ctrl2);
    w(s_mag, 0x0A, ctrl1);
    ms(30);
}
static bool mag(uint8_t *v)
{
    for (int i = 0; i < 200; i++) {
        if (r1(s_mag, 0x09) & 1) { rd(s_mag, 0x01, v, 6); return true; }
        vTaskDelay(1);
    }
    return false;
}
static void mag_still(const char *what, uint8_t ctrl1, uint8_t ctrl2, int n)
{
    static uint8_t raw[256 * 6];
    mag_set(ctrl1, ctrl2);
    int got = 0;
    int64_t t0 = esp_timer_get_time();
    while (got < n && mag(raw + got * 6)) got++;
    printf("BENCH mag %s ctrl1 %02x ctrl2 %02x us %lld n %d ", what, ctrl1, ctrl2, esp_timer_get_time() - t0, got);
    hex(raw, got * 6);
    printf("\n");
}

/* The motor, on until it is told to stop: a sine at 240 Hz of 1.8 V rms, against the driver's 3.3 V reference. */
static void motor_task(void *stop)
{
    static uint8_t chunk[50];
    for (int i = 0; i < 50; i++) chunk[i] = (int8_t)lround(127 * sin(2 * M_PI * i / 50));
    w(s_aw, 0x00, 0xAA);
    ms(3);
    w(s_aw, 0x4F, 0x04);
    w(s_aw, 0x4E, 0x40);
    w(s_aw, 0x46, 0x02); /* 12 kHz */
    w(s_aw, 0x07, 99);
    w(s_aw, 0x08, 0x01);
    w(s_aw, 0x09, 0x01);
    ms(1);
    while (!*(volatile bool *)stop) {
        if (r1(s_aw, 0x01) & 0x08) { vTaskDelay(1); continue; }
        uint8_t b[51] = {0x32};
        memcpy(b + 1, chunk, 50);
        if (i2c_master_transmit(s_aw, b, 51, 100) != ESP_OK) s_failed++;
    }
    w(s_aw, 0x09, 0x02);
    w(s_aw, 0x46, 0x42);
    vTaskDelete(NULL);
}
static void motor(bool on)
{
    static bool stop;
    stop = !on;
    if (on) xTaskCreate(motor_task, "motor", 4096, &stop, 5, NULL);
    ms(150);
}

/* A press of the top button, and then TURN_S seconds of the three sensors, some 60 a second. */
static void turned(const char *what, uint8_t which)
{
    light(which, 0x04);
    for (int64_t t0 = esp_timer_get_time(); gpio_get_level(TOP); vTaskDelay(10)) {
        if (esp_timer_get_time() - t0 > WAIT_S * 1000000LL) {
            printf("BENCH %s skipped\n", what);
            light(OFF, 0);
            return;
        }
    }
    imu_set(0x25, 0x65, 0x00); /* 224.2 Hz, 8 g, 1024 dps */
    mag_set(0x0D, 0x08);       /* 200 Hz, 8 G */
    light(which, 0x40);
    int64_t t0 = esp_timer_get_time();
    for (uint8_t v[18]; esp_timer_get_time() - t0 < TURN_S * 1000000LL;) {
        if (!mag(v)) break;
        rd(s_imu, 0x35, v + 6, 12);
        printf("BENCH turn %s %lld ", what, (esp_timer_get_time() - t0) / 1000);
        hex(v, 18);
        printf("\n");
        vTaskDelay(12);
    }
    light(OFF, 0);
}

static i2c_master_dev_handle_t device(i2c_master_bus_handle_t bus, uint8_t addr)
{
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = addr, .scl_speed_hz = 400000};
    i2c_master_dev_handle_t h;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &h));
    return h;
}

void app_main(void)
{
    ms(4000); /* for run.py to be listening */
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    s_imu = device(bus, 0x6A);
    s_mag = device(bus, 0x2C);
    s_led = device(bus, 0x30);
    s_aw = device(bus, 0x5A);
    gpio_set_direction(TOP, GPIO_MODE_INPUT);
    w(s_imu, 0x60, 0xB0);
    w(s_mag, 0x0B, 0x80);
    ms(50);
    w(s_mag, 0x0B, 0x00);
    printf("BENCH accelerometer 0x%02x revision 0x%02x  compass 0x%02x\n", r1(s_imu, 0), r1(s_imu, 1), r1(s_mag, 0));
    w(s_led, 0x00, 0x18); /* always on: without it the chip shuts down as the bus moves */
    light(OFF, 0);

    /* Still. The magnetometer's modes are of OSR1, OSR2, rate and range. */
    imu_still("fast", 0x23, 0x43, 0x00, 6);     /* 896.8 Hz, 8 g, 256 dps, no filter */
    imu_still("fine", 0x03, 0x03, 0x00, 6);     /* the same at 2 g and 16 dps */
    imu_still("filtered", 0x23, 0x43, 0x11, 4); /* its narrowest filter */
    imu_still("slow", 0x25, 0x45, 0x00, 4);     /* 224.2 Hz */
    mag_still("osr8", 0x0D, 0x0C, 256);         /* 200 Hz, 2 G, OSR1 8, OSR2 1 */
    mag_still("osr1", 0x3D, 0x0C, 256);
    mag_still("osr8.8", 0xCD, 0x0C, 256);
    mag_still("range8", 0x0D, 0x08, 256);
    mag_still("range30", 0x0D, 0x00, 256);

    /* The same with the vibration motor on, at its rated volts, and after it. */
    imu_set(0x23, 0x43, 0x00);
    mag_still("quiet", 0x0D, 0x08, 200);
    motor(true);
    mag_still("motor", 0x0D, 0x08, 200);
    /* And what the motion sensor feels of it, faster and slower than it shakes. */
    imu_still("motor", 0x23, 0x43, 0x00, 2);
    imu_still("motor", 0x24, 0x44, 0x00, 2);
    imu_still("motor", 0x25, 0x45, 0x00, 2);
    imu_still("motor", 0x26, 0x46, 0x00, 1);
    imu_still("motor", 0x23, 0x43, 0x11, 2);
    motor(false);
    ms(300);
    mag_still("after", 0x0D, 0x08, 200);

    turned("bare", GREEN);
    w(s_mag, 0x0A, 0x00);
    w(s_imu, 0x08, 0x00);
    printf("BENCH failed reads and writes: %d\nBENCH done\n", s_failed);
}
