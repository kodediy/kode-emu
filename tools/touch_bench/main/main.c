/* SPDX-License-Identifier: MIT */
/* What the Kode Dot's touch controller, a CST820, tells of a finger.
 *
 * First its registers, how long it takes to answer after its reset, and with
 * what. Then its frame (01h-0Ch) is read as fast as the bus goes, about twice
 * in a ms, and each time it changes is written down, with how many times its
 * INT was seen low. The screen says what to do; the top button goes on to the
 * next thing. Last, how it sleeps alone and what wakes it. */
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "glass.h"

#define TOP 35
#define RESET 7 /* the screen's and the touch's */
#define FRAME 12
#define CHANGES 400
#define QUIET_US 700000 /* since the last change: the contact is over, and any click told */
#define LIMIT_US (45 * 60 * 1000000LL)

/* MotionMask: 1 double clicks; 6 slides told again and again. */
static const struct { const char *name; int times; uint8_t mask; } ROUND[] = {
    {"tap", 6, 0}, {"right", 8, 0}, {"left", 8, 0}, {"up", 8, 6}, {"down", 8, 6}, {"double", 6, 1}, {"hold", 2, 0}, {"two", 5, 0},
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
    glass_step(r, ROUND[r].times, NOW_WORD);
    printf("TOUCH round %s mask %02x width %02x irq %02x\n", ROUND[r].name, set[0], set[1], set[2]);
    get(s_touch, 1, was, FRAME);
    int n = 0, ints = 0, done = 0, failed = 0;
    int64_t first = 0, last = 0, reads = 0, start = now();
    bool low = false, top = false;
    while (done < ROUND[r].times && now() < end) {
        int64_t t = now();
        /* A few reads for each look at the button. */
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
                /* Half a ms, now and not at the next read: the frame is written down already. */
                if (f[1]) glass_finger((f[2] & 0xF) << 8 | f[3], (f[4] & 0xF) << 8 | f[5]);
                if (f[1] == 2) glass_finger((f[8] & 0xF) << 8 | f[9], (f[10] & 0xF) << 8 | f[11]);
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
            done++;
            glass_word(ROUND[r].times - done, DONE_WORD);
            glass_wipe();
            vTaskDelay(pdMS_TO_TICKS(500));
            if (done < ROUND[r].times) glass_word(ROUND[r].times - done, NOW_WORD);
            /* A finger that did not wait for it is let go. */
            while (get(s_touch, 1, was, FRAME) && was[1] && now() < end) vTaskDelay(1);
        }
        bool t2 = !gpio_get_level(TOP);
        if (top && !t2) break;
        top = t2;
    }
    printf("TOUCH round %s: a read each %d us, %d failed\n", ROUND[r].name, reads ? (int)((now() - start) / reads) : 0, failed);
}

/* Left alone it goes to sleep; then, @what a finger does wakes it. */
static void sleeps(void)
{
    uint8_t v;
    put(s_touch, 0xEC, 0);
    put(s_touch, 0xFA, 0x10); /* gestures alone */
    put(s_touch, 0xF9, 2);
    glass_step(8, -1, -1);
    int64_t from = now();
    put(s_touch, 0xFE, 0);
    while (get(s_touch, 1, &v, 1) && now() - from < 12000000) vTaskDelay(pdMS_TO_TICKS(20));
    printf("TOUCH asleep after %d ms\n", (int)((now() - from) / 1000));
    glass_step(9, -1, -1);
    from = now();
    bool low = false;
    int64_t woke = 0;
    uint8_t f[FRAME] = {0}, was[FRAME] = {0};
    while (now() - from < 30000000 && !(woke && now() - woke > 1500000)) {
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
    put(s_led, 0x04, 0); /* the light, off */
    /* The screen's supply, P7 of the expander: high, and then an output. */
    uint8_t port;
    ESP_ERROR_CHECK(get(s_exp, 1, &port, 1) && put(s_exp, 1, port | 0x80) ? ESP_OK : ESP_FAIL);
    ESP_ERROR_CHECK(get(s_exp, 3, &port, 1) && put(s_exp, 3, port & 0x7F) ? ESP_OK : ESP_FAIL);
    vTaskDelay(pdMS_TO_TICKS(20));
    /* No NACK is worth a line: it is one of the things measured. */
    esp_log_level_set("*", ESP_LOG_NONE);
    restart();
    registers("up");
    glass_up();
    int64_t end = now() + LIMIT_US;
    for (int r = 0; r < ROUNDS; r++) round_of(r, end);
    registers("after");
    sleeps();
    glass_step(10, -1, -1);
    vTaskDelay(pdMS_TO_TICKS(2500));
    restart();
    printf("BENCH done\n");
}
