/* SPDX-License-Identifier: MIT */
/* What the Kode Dot's infrared receiver gives, in microseconds, of a real
 * remote and of its own emitters.
 *
 * The receiver is the C5's: the firmware that it already has records each
 * signal to 1 us and hands it over (kir_wire.h, as kode_slave_c5 has it), and
 * this asks for one after another. Nothing is judged here: read.py does.
 *
 * First it hears itself, alone; then a remote from near, one key held, from
 * some metres, and with a strong light on it. The glass says what to do and
 * how many are left, and TOP goes on to the next. */
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_event.h"
#include "esp_hosted.h"
#include "esp_hosted_misc.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "glass.h"
#include "kir_wire.h"
#include "nvs_flash.h"

#define TOP 35
#define RESET 7 /* the panel's and the touch's */
#define LIMIT_US (20 * 60 * 1000000LL)
#define APART_US 300000 /* a held key's signals come each 110 ms or less */
#define HELD_US 2500000
#define DONE_US 700000 /* that the glass says so; a key counts then too */

/* ---- The C5 */
typedef struct { int64_t at; uint8_t evt, status; uint16_t n; kir_symbol_t s[KIR_MAX_SYMBOLS]; } heard_t;
static QueueHandle_t s_heard; /* of heard_t *, from a few that go round */
static heard_t s_room[8];
static unsigned s_next, s_lost;

static void on_event(uint32_t id, const uint8_t *data, size_t len, void *ctx)
{
    if (len < 3 || data[1] != KIR_WIRE_VERSION) return;
    heard_t *h = &s_room[s_next % 8];
    h->at = esp_timer_get_time();
    h->evt = data[0];
    h->status = data[2];
    h->n = 0;
    if (h->evt == KIR_EVT_CAPTURE && len >= sizeof(kir_capture_t)) {
        kir_capture_t c;
        memcpy(&c, data, sizeof c);
        if (sizeof c + c.n * sizeof(kir_symbol_t) > len || c.n > KIR_MAX_SYMBOLS) return;
        h->n = c.n;
        memcpy(h->s, data + sizeof c, c.n * sizeof(kir_symbol_t));
    }
    if (xQueueSend(s_heard, &h, 0) == pdTRUE) s_next++;
    else s_lost++;
}

static bool ask(uint8_t op)
{
    kir_plain_t r = {.op = op, .version = KIR_WIRE_VERSION};
    return esp_hosted_send_custom_data(KIR_MSG_REQ, (uint8_t *)&r, sizeof r) == ESP_OK;
}

static bool send(uint32_t hz, const uint16_t *us, int n)
{
    static struct { kir_send_t h; kir_symbol_t s[KIR_MAX_SYMBOLS]; } __attribute__((packed)) r;
    r.h = (kir_send_t){.op = KIR_REQ_SEND, .version = KIR_WIRE_VERSION, .n = n / 2, .carrier_hz = hz};
    memcpy(r.s, us, n * sizeof *us);
    return esp_hosted_send_custom_data(KIR_MSG_REQ, (uint8_t *)&r, sizeof r.h + r.h.n * sizeof(kir_symbol_t)) == ESP_OK;
}

/* The next event within @ms, or NULL. */
static heard_t *next(int ms)
{
    heard_t *h;
    return xQueueReceive(s_heard, &h, pdMS_TO_TICKS(ms)) == pdTRUE ? h : NULL;
}

static void say(const char *what, const heard_t *h)
{
    printf("BENCH %s at %lld:", what, h->at);
    for (int i = 0; i < h->n; i++) printf(" %u %u", h->s[i].mark_us, h->s[i].space_us);
    printf("\n");
}

/* What it hears of its own emitters: @n marks and spaces at @hz. */
static void own(const char *what, uint32_t hz, const uint16_t *us, int n)
{
    char name[64];
    snprintf(name, sizeof name, "own %s %lu", what, (unsigned long)hz);
    bool there = false;
    send(hz, us, n);
    for (heard_t *h; (h = next(there ? 60 : 300));)
        if (h->evt == KIR_EVT_CAPTURE) { say(name, h); there = true; ask(KIR_REQ_ARM); }
        else if (h->status != KIR_OK) printf("BENCH %s: event %u says %u\n", name, h->evt, h->status);
    if (!there) printf("BENCH %s: nothing\n", name);
    vTaskDelay(pdMS_TO_TICKS(60));
}

static void owns(void)
{
    /* NEC, address 0x00FF and command 0x45: its marks and spaces. */
    uint16_t nec[68] = {9000, 4500};
    uint32_t bits = 0xFFu | 0x45u << 16 | (0xFFu ^ 0x45u) << 24;
    for (int i = 0; i < 32; i++) {
        nec[2 + 2 * i] = 560;
        nec[3 + 2 * i] = bits >> i & 1 ? 1690 : 560;
    }
    nec[66] = 560;
    nec[67] = 0;
    for (int i = 0; i < 5; i++) own("nec", 38000, nec, 68);
    /* The same at other carriers, and marks of so many cycles at its own. */
    static const uint32_t CARRIER[] = {28000, 30000, 33000, 36000, 40000, 43000, 46000, 50000, 56000, 70000};
    for (int i = 0; i < sizeof CARRIER / sizeof *CARRIER; i++) own("nec", CARRIER[i], nec, 68);
    for (int c = 2; c <= 40; c += c < 12 ? 1 : 7) {
        uint16_t us[16];
        char name[24];
        for (int i = 0; i < 16; i++) us[i] = i & 1 ? 1000 : c * 1000 / 38;
        us[15] = 0;
        snprintf(name, sizeof name, "cycles=%d", c);
        own(name, 38000, us, 16);
    }
}

static bool pressed(void)
{
    static bool was;
    bool now = !gpio_get_level(TOP), yes = now && !was;
    was = now;
    return yes;
}

/* What comes with nobody at a remote, for @ms. */
static void quiet(const char *name, int ms)
{
    int64_t from = esp_timer_get_time();
    printf("BENCH round %s at %lld\n", name, from);
    while (esp_timer_get_time() - from < ms * 1000LL) {
        heard_t *h = next(10);
        if (h && h->evt == KIR_EVT_CAPTURE) { ask(KIR_REQ_ARM); say(name, h); }
    }
}

/* @times keys of a remote, each held for @held at least, or TOP. */
static void keys(const char *name, int scene, int times, int64_t held, int64_t end)
{
    glass_step(scene, times, NOW_WORD);
    printf("BENCH round %s at %lld\n", name, esp_timer_get_time());
    int64_t first = 0, last = 0, done = 0;
    bool whole = false; /* noise alone is not a key */
    while (times && !pressed() && esp_timer_get_time() < end) {
        heard_t *h = next(10);
        if (h && h->evt == KIR_EVT_CAPTURE) {
            ask(KIR_REQ_ARM);
            if (!first) first = h->at;
            last = h->at;
            whole |= h->n >= 8;
            say(name, h);
        }
        if (done && esp_timer_get_time() - done > DONE_US) { glass_word(times, NOW_WORD); done = 0; }
        /* Some remotes tell of a held key only once: enough with waiting. */
        if (!first || esp_timer_get_time() - (last - first >= held ? last : first + held) < APART_US) continue;
        first = 0;
        if (!whole) continue;
        whole = false;
        glass_word(--times, DONE_WORD);
        done = esp_timer_get_time();
    }
    if (!times) vTaskDelay(pdMS_TO_TICKS(DONE_US / 1000));
}

/* The panel's supply, P7 of the expander, and its reset. */
static void supply(void)
{
    i2c_master_bus_handle_t bus;
    i2c_master_dev_handle_t e;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x20, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &e));
    gpio_set_level(RESET, 0);
    gpio_set_direction(RESET, GPIO_MODE_OUTPUT);
    uint8_t v;
    for (uint8_t r = 1; r <= 3; r += 2) { /* high, and then an output */
        if (i2c_master_transmit_receive(e, &r, 1, &v, 1, 100) != ESP_OK ||
            i2c_master_transmit(e, (uint8_t[]){r, r == 1 ? v | 0x80 : v & 0x7F}, 2, 100) != ESP_OK)
            printf("BENCH no supply for the glass\n");
    }
    vTaskDelay(pdMS_TO_TICKS(20));
    gpio_set_level(RESET, 1);
    vTaskDelay(pdMS_TO_TICKS(200));
}

void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(3000)); /* for run.py to be listening */
    supply();
    glass_up();
    glass_step(0, -1, -1);
    gpio_reset_pin(TOP); /* pulled up */
    gpio_set_direction(TOP, GPIO_MODE_INPUT);

    s_heard = xQueueCreate(7, sizeof(heard_t *));
    esp_event_loop_create_default();
    esp_hosted_init();
    esp_hosted_coprocessor_fwver_t v = {0};
    if (esp_hosted_connect_to_slave() != ESP_OK || esp_hosted_get_coprocessor_fwversion(&v) != ESP_OK) {
        printf("BENCH the C5 does not answer\nBENCH done\n");
        return;
    }
    printf("BENCH the C5 has esp-hosted %lu.%lu.%lu\n", v.major1, v.minor1, v.patch1);
    ESP_ERROR_CHECK(esp_hosted_register_custom_callback(KIR_MSG_EVT, on_event, NULL));
    ask(KIR_REQ_ARM); /* and again after each signal */
    owns();
    quiet("dark", 2000);
    glass_white();
    quiet("white", 3000);
    printf("BENCH free memory %u, at least %u\n", (unsigned)esp_get_free_heap_size(), (unsigned)esp_get_minimum_free_heap_size());

    int64_t end = esp_timer_get_time() + LIMIT_US;
    keys("near", 1, 5, 0, end);
    keys("hold", 2, 2, HELD_US, end);
    keys("far", 3, 5, 0, end);
    glass_step(4, -1, READY_WORD);
    while (!pressed() && esp_timer_get_time() < end) vTaskDelay(pdMS_TO_TICKS(10));
    glass_step(5, -1, -1);
    quiet("lamp", 5000);
    keys("light", 6, 5, 0, end);
    glass_step(7, -1, -1);
    vTaskDelay(pdMS_TO_TICKS(2500));
    printf("BENCH lost %u\nBENCH done\n", s_lost);
}
