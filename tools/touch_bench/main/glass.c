/* SPDX-License-Identifier: MIT */
#include "glass.h"
#include <stdbool.h>
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_io.h"
#include "esp_ldo_regulator.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "words.h"

#define STEPS 8 /* of the eleven scenes, those with a number */
#define DOT 10
#define DOTS 600
#define GREEN COLOUR(60, 220, 110)
#define WHITE COLOUR(255, 255, 255)
#define GREY COLOUR(170, 170, 170)
#define YELLOW COLOUR(255, 210, 40)
#define BLUE COLOUR(70, 150, 255)

static esp_lcd_panel_io_handle_t s_io;
static struct { const picture_t *p; int x, y; uint16_t colour; } s_scene[8];
static int s_items, s_step, s_dots;
static struct { short x, y; } s_dot[DOTS];

static void add(const picture_t *p, int middle, int y, uint16_t colour)
{
    s_scene[s_items].p = p;
    s_scene[s_items].x = middle - p->w / 2;
    s_scene[s_items].y = y;
    s_scene[s_items++].colour = colour;
}

static void compose(int step, int left, int word)
{
    s_items = 0;
    s_step = step;
    if (step < STEPS) add(&STEP[step], W / 2, 40, GREY);
    add(&TITLE[step], W / 2, 84, WHITE);
    add(&DETAIL[step], W / 2, 206, GREY);
    add(&ICON[step], left < 0 ? W / 2 : 130, 256, YELLOW);
    if (left >= 0) {
        add(&DIGIT[left], 280, 256, WHITE);
        add(&WORD[LEFT_WORD], 280, 352, GREY);
    }
    if (word >= 0) add(&WORD[word], W / 2, 398, word == DONE_WORD ? GREEN : YELLOW);
    if (step < STEPS) add(&WORD[SKIP_WORD], W / 2, 458, GREY);
}

static uint16_t pixel(int x, int y)
{
    for (int i = 0; i < s_items; i++) {
        const picture_t *p = s_scene[i].p;
        int c = x - s_scene[i].x, r = y - s_scene[i].y;
        if (c < 0 || r < 0 || c >= p->w || r >= p->h) continue;
        int at = r * p->w + c, level = p->bits[at / 4] >> (6 - at % 4 * 2) & 3;
        uint16_t v = s_scene[i].colour;
        if (level) return (v >> 11) * level / 3 << 11 | (v >> 5 & 63) * level / 3 << 5 | (v & 31) * level / 3;
    }
    return 0;
}

static void send(int c, const void *v, int n) { esp_lcd_panel_io_tx_param(s_io, c, v, n); }

/* The scene in a rectangle, or one colour. Its corner and its size are even: the panel takes no other. */
static void draw(int x, int y, int w, int h, const uint16_t *colour)
{
    int a = x + 22, b = a + w - 1, d = y + h - 1; /* the glass begins at column 22 of the memory */
    send(0x2A, (uint8_t[]){a >> 8, a, b >> 8, b}, 4);
    send(0x2B, (uint8_t[]){y >> 8, y, d >> 8, d}, 4);
    uint16_t some[64];
    int n = 0, c = 0x2C;
    for (int i = 0; i < w * h; i++) {
        some[n++] = colour ? *colour : pixel(x + i % w, y + i / w);
        if (n == 64 || i == w * h - 1) {
            send(c, some, n * 2);
            c = 0x3C;
            n = 0;
        }
    }
}

void glass_up(void)
{
    esp_ldo_channel_handle_t ldo;
    esp_lcd_dsi_bus_handle_t bus;
    ESP_ERROR_CHECK(esp_ldo_acquire_channel(&(esp_ldo_channel_config_t){.chan_id = 3, .voltage_mv = 2500}, &ldo));
    ESP_ERROR_CHECK(esp_lcd_new_dsi_bus(&(esp_lcd_dsi_bus_config_t){.num_data_lanes = 1, .lane_bit_rate_mbps = 360}, &bus));
    ESP_ERROR_CHECK(esp_lcd_new_panel_io_dbi(bus, &(esp_lcd_dbi_io_config_t){.lcd_cmd_bits = 8, .lcd_param_bits = 8}, &s_io));
    send(0x00, NULL, 0); /* the first may be lost */
    vTaskDelay(pdMS_TO_TICKS(2));
    send(0xFE, (uint8_t[]){0}, 1);
    send(0x3A, (uint8_t[]){0x55}, 1);
    send(0x53, (uint8_t[]){0x20}, 1);
    send(0x51, (uint8_t[]){0}, 1);
    send(0x11, NULL, 0);
    vTaskDelay(pdMS_TO_TICKS(130));
    draw(0, 0, W, H, &(uint16_t){0});
    send(0x29, NULL, 0);
    send(0x51, (uint8_t[]){0xC0}, 1);
}

void glass_step(int step, int left, int word)
{
    compose(step, left, word);
    s_dots = 0;
    draw(0, 0, W, H, NULL);
}

void glass_word(int left, int word)
{
    compose(s_step, left, word);
    draw(210, 256, 140, 90, NULL);
    draw(100, 394, 210, 56, NULL);
}

void glass_finger(int x, int y)
{
    x = (x - DOT / 2) & ~1, y = (y - DOT / 2) & ~1;
    if (x < 0 || y < 0 || x > W - DOT || y > H - DOT || s_dots == DOTS) return;
    if (s_dots && s_dot[s_dots - 1].x == x && s_dot[s_dots - 1].y == y) return;
    s_dot[s_dots].x = x;
    s_dot[s_dots++].y = y;
    draw(x, y, DOT, DOT, &(uint16_t){BLUE});
}

void glass_wipe(void)
{
    while (s_dots) {
        s_dots--;
        draw(s_dot[s_dots].x, s_dot[s_dots].y, DOT, DOT, NULL);
    }
}
