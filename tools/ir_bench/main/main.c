/* SPDX-License-Identifier: MIT */
/* What the Kode Dot's infrared receiver gives, in microseconds, of a real
 * remote and of its own emitters.
 *
 * The receiver is the C5's: the firmware that it already has records each
 * signal to 1 us and hands it over (kir_wire.h, as kode_slave_c5 has it), and
 * this asks for one after another. Nothing is judged here: read.py does.
 *
 * Rounds, by the colour of the light: white, it hears itself, alone; blue, a
 * remote from near; violet, from some metres; yellow, with a strong light on
 * it. The light blinks green with each signal, and TOP goes on to the next. */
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
#include "kir_wire.h"
#include "nvs_flash.h"

#define TOP 35
#define LIMIT_US (15 * 60 * 1000000LL)
enum { OFF, GREEN, BLUE = 4, YELLOW = 17, VIOLET = 20, WHITE = 21 };
static const struct { const char *name; int light; } ROUND[] = {{"near", BLUE}, {"far", VIOLET}, {"light", YELLOW}};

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

/* ---- Its light */
static i2c_master_dev_handle_t s_led;
static void put(uint8_t r, uint8_t v) { i2c_master_transmit(s_led, (uint8_t[]){r, v}, 2, 100); }
static void light(int which) { put(0x04, which); }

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

void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(3000)); /* for run.py to be listening */
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_device_config_t d = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x30, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_led));
    put(0x00, 0x18);
    for (int i = 0; i < 3; i++) put(0x06 + i, 23); /* 3 mA each */
    light(WHITE);
    gpio_reset_pin(TOP); /* pulled up */
    gpio_set_direction(TOP, GPIO_MODE_INPUT);

    s_heard = xQueueCreate(7, sizeof(heard_t *));
    esp_event_loop_create_default();
    esp_hosted_init();
    esp_hosted_coprocessor_fwver_t v = {0};
    if (esp_hosted_connect_to_slave() != ESP_OK || esp_hosted_get_coprocessor_fwversion(&v) != ESP_OK) {
        printf("BENCH the C5 does not answer\nBENCH done\n");
        light(OFF);
        return;
    }
    printf("BENCH the C5 has esp-hosted %lu.%lu.%lu\n", v.major1, v.minor1, v.patch1);
    ESP_ERROR_CHECK(esp_hosted_register_custom_callback(KIR_MSG_EVT, on_event, NULL));
    ask(KIR_REQ_ARM); /* and again after each signal */
    owns();
    printf("BENCH free memory %u, at least %u\n", (unsigned)esp_get_free_heap_size(), (unsigned)esp_get_minimum_free_heap_size());

    int64_t end = esp_timer_get_time() + LIMIT_US;
    for (int round = 0; round < 3 && esp_timer_get_time() < end; round++) {
        light(ROUND[round].light);
        printf("BENCH round %s at %lld\n", ROUND[round].name, esp_timer_get_time());
        int64_t dark = 0;
        while (!pressed() && esp_timer_get_time() < end) {
            heard_t *h = next(10);
            if (h && h->evt == KIR_EVT_CAPTURE) {
                ask(KIR_REQ_ARM);
                light(GREEN);
                dark = h->at + 60000;
                say(ROUND[round].name, h);
            }
            if (dark && esp_timer_get_time() > dark) { light(ROUND[round].light); dark = 0; }
        }
    }
    light(OFF);
    printf("BENCH lost %u\nBENCH done\n", s_lost);
}
