/* SPDX-License-Identifier: MIT */
/* What the Kode Dot's touch controller, a CST820, tells of a finger.
 *
 * First its registers, how long it takes to answer after its reset, and with
 * what. Then its frame (01h-0Ch) is read as fast as the bus goes, about twice
 * in a ms, and each time it changes is written down, with how many times its
 * INT was seen low. The light says what to do (README.md); the top button goes
 * on to the next thing. Last, how it sleeps alone and what wakes it. */
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define TOP 35
#define RESET 7 /* the screen's and the touch's */
#define FRAME 12
#define CHANGES 400
#define QUIET_US 700000 /* since the last change: the contact is over, and any click told */
#define LIMIT_US (45 * 60 * 1000000LL)
enum { OFF, GREEN, BLUE = 4, CYAN, RED = 16, YELLOW, VIOLET = 20, WHITE };

/* MotionMask: 1 double clicks; 6 slides told again and again. */
static const struct { const char *name; int light, times; bool blinks; uint8_t mask; } ROUND[] = {
    {"tap", BLUE, 6, false, 0},    {"right", RED, 8, false, 0},  {"left", YELLOW, 8, false, 0},
    {"up", VIOLET, 8, false, 6},   {"down", CYAN, 8, false, 6},  {"double", WHITE, 6, false, 1},
    {"hold", BLUE, 2, true, 0},    {"two", RED, 5, true, 0},
};
#define ROUNDS (int)(sizeof ROUND / sizeof *ROUND)

static i2c_master_dev_handle_t s_exp, s_led, s_touch;

static bool get(i2c_master_dev_handle_t d, uint8_t r, uint8_t *v, int n)
{
    return i2c_master_transmit_receive(d, &r, 1, v, n, 20) == ESP_OK;
}
static bool put(i2c_master_dev_handle_t d, uint8_t r, uint8_t v)
{
    return i2c_master_transmit(d, (uint8_t[]){r, v}, 2, 20) == ESP_OK;
}
static void light(int which) { put(s_led, 0x04, which); }
static int64_t now(void) { return esp_timer_get_time(); }

static void registers(const char *when)
{
    static uint8_t v[256];
    for (int r = 0; r < 256; r += 16)
        if (!get(s_touch, r, v + r, 16)) printf("TOUCH %s: no answer at 0x%02x\n", when, r);
    for (int r = 0; r < 256; r += 16) {
        printf("TOUCH %s %02x:", when, r);
        for (int i = 0; i < 16; i++) printf(" %02x", v[r + i]);
        printf("\n");
    }
}

/* Its reset, and how long until it answers. */
static void restart(void)
{
    gpio_set_level(RESET, 0);
    vTaskDelay(pdMS_TO_TICKS(10));
    int64_t from = now();
    gpio_set_level(RESET, 1);
    uint8_t v;
    while (!get(s_touch, 0xA7, &v, 1) && now() - from < 1000000) {}
    printf("TOUCH answers %d us after its reset, with 0x%02x\n", (int)(now() - from), v);
    vTaskDelay(pdMS_TO_TICKS(200));
}

static struct { int us; uint8_t frame[FRAME]; } s_seen[CHANGES];

/* One round: contacts until there are enough, or the top button. */
static void round_of(int r, int64_t end)
{
    put(s_touch, 0xEC, ROUND[r].mask);
    put(s_touch, 0xFA, 0x70); /* reports, changes and gestures */
    put(s_touch, 0xED, 20);   /* 2 ms low, to be seen */
    uint8_t set[3] = {0}, was[FRAME] = {0}, f[FRAME];
    get(s_touch, 0xEC, set, 2);
    get(s_touch, 0xFA, set + 2, 1);
    printf("TOUCH round %s mask %02x width %02x irq %02x\n", ROUND[r].name, set[0], set[1], set[2]);
    get(s_touch, 1, was, FRAME);
    int n = 0, ints = 0, done = 0, failed = 0;
    int64_t first = 0, last = 0, reads = 0, start = now();
    bool low = false, top = false;
    while (done < ROUND[r].times && now() < end) {
        int64_t t = now();
        light(ROUND[r].blinks && t / 200000 % 2 ? OFF : ROUND[r].light);
        /* A few reads for each word to the light. */
        for (int i = 0; i < 40; i++) {
            uint8_t port = 0xFF;
            get(s_exp, 0, &port, 1);
            bool l = !(port >> 6 & 1);
            ints += l && !low;
            low = l;
            t = now();
            if (!get(s_touch, 1, f, FRAME)) { failed++; continue; }
            reads++;
            if (memcmp(f, was, FRAME)) {
                memcpy(was, f, FRAME);
                if (!n) first = t;
                if (n < CHANGES) {
                    s_seen[n].us = (int)(t - first);
                    memcpy(s_seen[n].frame, f, FRAME);
                }
                n++;
                last = t;
            }
        }
        if (n && !was[1] && now() - last > QUIET_US) {
            printf("TOUCH %s ints %d changes %d:", ROUND[r].name, ints, n);
            for (int i = 0; i < n && i < CHANGES; i++) {
                printf(" %d=", s_seen[i].us);
                for (int b = 0; b < FRAME; b++) printf("%02x", s_seen[i].frame[b]);
            }
            printf("\n");
            n = ints = 0;
            light(GREEN); /* seen */
            vTaskDelay(pdMS_TO_TICKS(150));
            get(s_touch, 1, was, FRAME);
            done++;
        }
        bool t2 = !gpio_get_level(TOP);
        if (top && !t2) break;
        top = t2;
    }
    printf("TOUCH round %s: a read each %d us, %d failed\n", ROUND[r].name, reads ? (int)((now() - start) / reads) : 0, failed);
    for (int i = 0; i < 6; i++) {
        light(i & 1 ? OFF : GREEN);
        vTaskDelay(pdMS_TO_TICKS(120));
    }
}

/* Left alone it goes to sleep; then, @what a finger does wakes it. */
static void sleeps(void)
{
    uint8_t v;
    put(s_touch, 0xEC, 0);
    put(s_touch, 0xFA, 0x10); /* gestures alone */
    put(s_touch, 0xF9, 2);
    light(OFF);
    int64_t from = now();
    put(s_touch, 0xFE, 0);
    while (get(s_touch, 1, &v, 1) && now() - from < 12000000) vTaskDelay(pdMS_TO_TICKS(20));
    printf("TOUCH asleep after %d ms\n", (int)((now() - from) / 1000));
    light(VIOLET);
    from = now();
    bool low = false;
    int64_t woke = 0;
    uint8_t f[FRAME] = {0}, was[FRAME] = {0};
    while (now() - from < 15000000 && !(woke && now() - woke > 1500000)) {
        uint8_t port = 0xFF;
        get(s_exp, 0, &port, 1);
        bool l = !(port >> 6 & 1);
        if (l && !low) printf("TOUCH INT at %d us\n", (int)(now() - from));
        low = l;
        if (get(s_touch, 1, f, FRAME)) {
            if (!woke) printf("TOUCH answers at %d us\n", (int)((woke = now()) - from));
            if (memcmp(f, was, FRAME)) {
                memcpy(was, f, FRAME);
                printf("TOUCH wake %d=", (int)(now() - from));
                for (int b = 0; b < FRAME; b++) printf("%02x", f[b]);
                printf("\n");
            }
        }
    }
}

void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(4000)); /* for run.py to be listening */
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x20, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_exp));
    d.device_address = 0x30;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_led));
    d.device_address = 0x15;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_touch));
    gpio_reset_pin(TOP);
    gpio_set_direction(TOP, GPIO_MODE_INPUT);
    gpio_set_level(RESET, 1);
    gpio_set_direction(RESET, GPIO_MODE_OUTPUT);
    put(s_led, 0x00, 0x18);
    for (int i = 0; i < 3; i++) put(s_led, 0x06 + i, 23); /* 3 mA each */
    /* No NACK is worth a line: it is one of the things measured. */
    esp_log_level_set("*", ESP_LOG_NONE);
    restart();
    registers("up");
    int64_t end = now() + LIMIT_US;
    for (int r = 0; r < ROUNDS; r++) round_of(r, end);
    registers("after");
    sleeps();
    restart();
    light(OFF);
    printf("BENCH done\n");
}
