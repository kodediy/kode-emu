/* SPDX-License-Identifier: MIT */
/* How the Kode Dot's six buttons bounce, pressed by a hand.
 *
 * TOP is a pin of the P4: a core does nothing but look at it, and times each
 * change to 1 us. The other five are behind the expander, whose input port is
 * read again with every byte of a long read: a look each 22.5 us at 400 kHz.
 * Its INT, which the same core counts, falls with changes too short for that.
 *
 * Rounds, by the colour of the light: blue, softly; red, hard; violet, as
 * quick as one can; yellow, the bottom one held for half a second, for its
 * line is slow to rise after a while down. Green says that the button just
 * pressed has enough. */
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "soc/gpio_struct.h"

#define TOP 35
#define INT 6
#define PRESSES 8
#define QUIET_US 150000
#define LIMIT_US (20 * 60 * 1000000LL)
#define LOOK 1024 /* bytes of a read, 23 ms */
#define EDGES 256
enum { OFF, GREEN, BLUE = 4, RED = 16, YELLOW = 17, VIOLET = 20, WHITE = 21 };
#define ROUNDS 4
#ifndef BENCH_SKIP
#define BENCH_SKIP "" /* buttons that are not asked for, as one that is broken */
#endif
#ifndef BENCH_FROM
#define BENCH_FROM 0 /* the first round */
#endif

/* In the order of the expander's bits, and then TOP. */
static const char *const NAME[6] = {"bottom", "up", "left", "down", "right", "top"};
static const struct { const char *name; int light; bool bottom; } ROUND[ROUNDS] = {
    {"soft", BLUE, false}, {"hard", RED, false}, {"quick", VIOLET, false}, {"held", YELLOW, true}};


static i2c_master_dev_handle_t s_exp, s_led;
static int s_failed;

/* ---- The core that looks at TOP. */
#define RING 1024
static int64_t s_at[RING];
static atomic_uint s_put;
static atomic_uint s_falls; /* of the expander's INT */

static void watch(void *arg)
{
    bool was = true, in = true;
    for (;;) {
        bool now = GPIO.in1.val >> (TOP - 32) & 1, i = GPIO.in.val >> INT & 1;
        if (now != was) {
            unsigned n = atomic_load(&s_put);
            s_at[n % RING] = esp_timer_get_time();
            atomic_store(&s_put, n + 1);
            was = now;
        }
        if (in && !i) atomic_fetch_add(&s_falls, 1);
        in = i;
    }
}

/* ---- What each button did since it was last still: the times it changed at. */
typedef struct { int64_t at[EDGES]; int n; bool down; int presses; } button_t;
static button_t s_b[6];

static void change(int b, int64_t at)
{
    button_t *k = &s_b[b];
    if (k->n < EDGES) k->at[k->n] = at;
    k->n++;
    k->down = !k->down;
}

static void put(i2c_master_dev_handle_t d, uint8_t r, uint8_t v)
{
    if (i2c_master_transmit(d, (uint8_t[]){r, v}, 2, 100) != ESP_OK) s_failed++;
}
static uint8_t get(i2c_master_dev_handle_t d, uint8_t r)
{
    uint8_t v = 0;
    if (i2c_master_transmit_receive(d, &r, 1, &v, 1, 100) != ESP_OK) s_failed++;
    return v;
}
static void light(int which) { put(s_led, 0x04, which); }

static int asked(int round)
{
    int n = 0;
    for (int b = 0; b < 6; b++) n += !strstr(BENCH_SKIP, NAME[b]) && (!b || !ROUND[round].bottom);
    return n;
}

/* What the expander does with a command byte that has more than its two bits. */
static void commands(void)
{
    uint8_t was = get(s_exp, 2);
    for (int high = 4; high < 256; high <<= 1) {
        int failed = s_failed;
        put(s_exp, high | 2, 0x15);
        int refused = s_failed - failed;
        uint8_t got = get(s_exp, 2);
        put(s_exp, 2, 0x15);
        failed = s_failed;
        uint8_t back = get(s_exp, high | 2);
        printf("BENCH command 0x%02x: written %d, refused %d; read 0x%02x, refused %d\n", high | 2, got == 0x15, refused,
               back, s_failed - failed);
        put(s_exp, 2, was);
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
    for (int i = 0; i < 2; i++) {
        gpio_reset_pin(i ? INT : TOP); /* pulled up */
        gpio_set_direction(i ? INT : TOP, GPIO_MODE_INPUT);
    }
    put(s_led, 0x00, 0x18);
    for (int i = 0; i < 3; i++) put(s_led, 0x06 + i, 23); /* 3 mA each */
    printf("BENCH expander out 0x%02x polarity 0x%02x config 0x%02x\n", get(s_exp, 1), get(s_exp, 2), get(s_exp, 3));
    commands();
    xTaskCreatePinnedToCore(watch, "watch", 3072, NULL, configMAX_PRIORITIES - 1, NULL, 1);

    static uint8_t look[LOOK];
    uint8_t seen = get(s_exp, 0) & 31; /* and the port stays chosen */
    unsigned taken = 0, falls = atomic_load(&s_falls);
    int round = BENCH_FROM, enough = 0;
    int64_t last = 0, spent = 0, looks = 0, end = esp_timer_get_time() + LIMIT_US;
    light(ROUND[round].light);
    printf("BENCH ready\n");
    while (round < ROUNDS && esp_timer_get_time() < end) {
        int64_t t0 = esp_timer_get_time();
        if (i2c_master_receive(s_exp, look, LOOK, 200) != ESP_OK) { s_failed++; continue; }
        int64_t t1 = esp_timer_get_time();
        spent += t1 - t0;
        looks++;
        for (int i = 0; i < LOOK; i++) {
            uint8_t now = look[i] & 31, diff = now ^ seen;
            if (!diff) continue;
            seen = now;
            last = t0 + (t1 - t0) * (i + 1) / LOOK;
            for (int b = 0; b < 5; b++)
                if (diff >> b & 1) change(b, last);
        }
        for (unsigned n = atomic_load(&s_put); taken != n; taken++) change(5, last = s_at[taken % RING]);

        bool still = last && esp_timer_get_time() - last > QUIET_US;
        for (int b = 0; b < 6; b++) still &= !s_b[b].down;
        if (!still) continue;
        last = 0;
        bool good = false;
        unsigned f = atomic_load(&s_falls);
        for (int b = 0; b < 6; b++) {
            button_t *k = &s_b[b];
            if (!k->n) continue;
            printf("BENCH %s %s int %u edges %d:", ROUND[round].name, NAME[b], f - falls, k->n);
            for (int i = 1; i < k->n && i < EDGES; i++) printf(" %d", (int)(k->at[i] - k->at[i - 1]));
            printf("\n");
            k->n = 0;
            if (++k->presses == PRESSES && !strstr(BENCH_SKIP, NAME[b]) && (!b || !ROUND[round].bottom)) enough++;
            good |= k->presses >= PRESSES;
        }
        falls = f;
        light(good ? GREEN : ROUND[round].light);
        if (enough == asked(round)) {
            enough = 0;
            for (int b = 0; b < 6; b++) s_b[b].presses = 0;
            for (int i = 0; i < 6; i++) {
                light(i & 1 ? OFF : WHITE);
                vTaskDelay(pdMS_TO_TICKS(200));
            }
            if (++round < ROUNDS) light(ROUND[round].light);
            printf("BENCH round %d\n", round);
            get(s_exp, 0);
        }
    }
    light(OFF);
    printf("BENCH a look each %.1f us\n", (double)spent / looks / LOOK);
    printf("BENCH failed reads and writes: %d\nBENCH done\n", s_failed);
}
