#include "glass.h"
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_io.h"
#include "esp_ldo_regulator.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "words.h"

#ifdef MOST_LOUD
#define WAYS LOUD_WAY
#define FIRST 1
#else
#define WAYS WAY
#define FIRST 0
#endif
enum { W = 410, H = 502 };
// Red, green and blue as this link takes them: red in the low five bits.
#define COLOUR(r, g, b) ((uint16_t)((b) >> 3 << 11 | (g) >> 2 << 5 | (r) >> 3))
#define WHITE COLOUR(255, 255, 255)
#define GREY COLOUR(170, 170, 170)
#define DIM COLOUR(80, 80, 80)
#define YELLOW COLOUR(255, 210, 40)

static esp_lcd_panel_io_handle_t s_io;
static struct { const picture_t *p; int x, y; uint16_t colour; } s_scene[10];
static int s_items;

static void add(int word, int y, uint16_t colour)
{
    const picture_t *p = &WORD[word];
    s_scene[s_items].p = p;
    s_scene[s_items].x = (W - p->w) / 2;
    s_scene[s_items].y = y;
    s_scene[s_items++].colour = colour;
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

// The scene in a rectangle. Its corner and its size are even: the panel takes no other.
static void draw(int x, int y, int w, int h)
{
    int a = x + 22, b = a + w - 1, d = y + h - 1; // the glass begins at column 22 of the memory
    send(0x2A, (uint8_t[]){a >> 8, a, b >> 8, b}, 4);
    send(0x2B, (uint8_t[]){y >> 8, y, d >> 8, d}, 4);
    uint16_t some[64];
    int n = 0, c = 0x2C;
    for (int i = 0; i < w * h; i++) {
        some[n++] = pixel(x + i % w, y + i / w);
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
    send(0x00, NULL, 0); // the first may be lost
    vTaskDelay(pdMS_TO_TICKS(2));
    send(0xFE, (uint8_t[]){0}, 1);
    send(0x3A, (uint8_t[]){0x55}, 1);
    send(0x53, (uint8_t[]){0x20}, 1);
    send(0x51, (uint8_t[]){0}, 1);
    send(0x11, NULL, 0);
    vTaskDelay(pdMS_TO_TICKS(130));
    s_items = 0;
    add(LOADING, 230, WHITE);
    draw(0, 0, W, H);
    send(0x29, NULL, 0);
    send(0x51, (uint8_t[]){0xC0}, 1);
}

void glass_show(int way, int piece, int down_db)
{
    static int s_way = -1, s_piece, s_down;
    s_items = 0;
    add(TITLE, 40, GREY);
    for (int i = FIRST; i < 3; i++) add(WAYS + i, 88 + 62 * i, i == way ? YELLOW : DIM);
    add(PIECE + piece, 286, WHITE);
    add(VOLUME + down_db / 3, 336, YELLOW);
    for (int i = 0; i < 3; i++) add(HINT + i, 388 + 28 * i, GREY);
    if (s_way < 0) draw(0, 0, W, H);
    else if (way != s_way) {
        draw(0, 88 + 62 * s_way, W, 60);
        draw(0, 88 + 62 * way, W, 60);
    }
    if (piece != s_piece) draw(0, 286, W, 42);
    if (down_db != s_down) draw(0, 336, W, 38);
    s_way = way;
    s_piece = piece;
    s_down = down_db;
}
