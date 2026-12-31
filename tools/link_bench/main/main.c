/* SPDX-License-Identifier: MIT */
/* The Kode Dot's screen at 24 bits a pixel: does its one DSI lane carry it?
 *
 * First alone: each way of driving the lane shows the hardest pictures for some
 * seconds, with the P4's PSRAM kept busy, and then the panel is asked how many
 * packets came wrong (05h: their ECC or CRC). Then how long the P4's 2D
 * accelerator takes at each depth. Last, pictures for a person (README.md).
 *
 * A 24-bit picture of 410 x 502 is 77,182.5 words of the DMA's 64 bits, and
 * ESP-IDF's DPI driver asks for 77,182: the last pixel and a third never
 * arrive. __wrap_dw_gdma_lli_config_transfer asks for one word more, which is
 * inside what is allocated. "cut" in the table is ESP-IDF's own way. */
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "driver/ppa.h"
#include "esp_attr.h"
#include "esp_cache.h"
#include "esp_heap_caps.h"
#include "esp_lcd_mipi_dsi.h"
#include "esp_lcd_panel_io.h"
#include "esp_lcd_panel_ops.h"
#include "esp_ldo_regulator.h"
#include "esp_private/dw_gdma.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "hal/mipi_dsi_brg_ll.h"
#include "hal/mipi_dsi_host_ll.h"
#include "words.h"

#define W 410
#define H 502
#define TALL 760 /* the picture that moves */
#define TOP 35
#define RESET 7 /* the screen's and the touch's */
#define UP64(n) (((n) + 63) & ~63)

typedef struct { int bits, mbps; bool cut; } drive_t;
static const drive_t DRIVE[] = {{16, 360}, {24, 480}, {24, 500}, {24, 360}, {16, 480}, {24, 480, true}};
#define DRIVES (int)(sizeof DRIVE / sizeof *DRIVE)
static const char *const PICTURE[] = {"glow", "text", "noise", "5aa5", "white"};

static bool s_cut;
static i2c_master_dev_handle_t s_exp;
static esp_ldo_channel_handle_t s_ldo;
static esp_lcd_dsi_bus_handle_t s_bus;
static esp_lcd_panel_io_handle_t s_io;
static esp_lcd_panel_handle_t s_panel;
static uint8_t *s_fb[2], *s_tall[2]; /* s_tall: 16 bits, 24 bits */
static ppa_client_handle_t s_srm, s_fill, s_blend;
static volatile bool s_stop, s_stopped, s_busy;
static volatile uint32_t s_frames, s_underruns, s_missed, s_host, s_st0, s_st1;
static int64_t s_end;

esp_err_t __real_dw_gdma_lli_config_transfer(dw_gdma_lli_handle_t, const dw_gdma_block_transfer_config_t *);
esp_err_t __wrap_dw_gdma_lli_config_transfer(dw_gdma_lli_handle_t l, const dw_gdma_block_transfer_config_t *c)
{
    dw_gdma_block_transfer_config_t mine = *c;
    if (!s_cut && mine.size == W * H * 3 / 8) mine.size++;
    return __real_dw_gdma_lli_config_transfer(l, &mine);
}

static bool IRAM_ATTR on_frame(esp_lcd_panel_handle_t p, esp_lcd_dpi_panel_event_data_t *e, void *u)
{
    int64_t t = esp_timer_get_time();
    if (s_frames > 2 && t - s_end > 25000) s_missed = s_missed + 1;
    s_end = t;
    s_frames = s_frames + 1;
    if (MIPI_DSI_BRIDGE.int_raw.underrun_int_raw) {
        s_underruns = s_underruns + 1;
        mipi_dsi_brg_ll_clear_interrupt_status(&MIPI_DSI_BRIDGE, MIPI_DSI_BRG_LL_EVENT_UNDERRUN);
    }
    uint32_t a = MIPI_DSI_HOST.int_st0.val, b = MIPI_DSI_HOST.int_st1.val;
    if (a || b) s_host = s_host + 1;
    s_st0 = s_st0 | a;
    s_st1 = s_st1 | b;
    return false;
}
/* Only blanking is on the lane here: the picture stays whole in the panel. */
static bool IRAM_ATTR on_vsync(esp_lcd_panel_handle_t p, esp_lcd_dpi_panel_event_data_t *e, void *u)
{
    if (s_stop) {
        s_stop = false;
        MIPI_DSI_HOST.mode_cfg.cmd_video_mode = 1;
        s_stopped = true;
    }
    return false;
}

static void ms(int n) { vTaskDelay(pdMS_TO_TICKS(n)); }
static void say(uint8_t c, const void *v, int n) { esp_lcd_panel_io_tx_param(s_io, c, v, n); }

/* ESP-IDF's own read has no deadline: this one gives up. -1: no answer. */
static int ask_once(uint8_t c)
{
    dsi_host_dev_t *h = &MIPI_DSI_HOST;
    for (int i = 0; i < 64 && !mipi_dsi_host_ll_gen_is_read_fifo_empty(h); i++) mipi_dsi_host_ll_gen_read_payload_fifo(h);
    mipi_dsi_host_ll_gen_set_packet_header(h, 0, MIPI_DSI_DT_SET_MAXIMUM_RETURN_PKT, 0, 1);
    mipi_dsi_host_ll_enable_bta(h, true);
    mipi_dsi_host_ll_gen_set_rx_vcid(h, 0);
    mipi_dsi_host_ll_gen_set_packet_header(h, 0, MIPI_DSI_DT_DCS_READ_0, 0, c);
    int64_t end = esp_timer_get_time() + 50000;
    while (mipi_dsi_host_ll_gen_is_read_cmd_busy(h) || mipi_dsi_host_ll_gen_is_read_fifo_empty(h))
        if (esp_timer_get_time() > end) return -1;
    return mipi_dsi_host_ll_gen_read_payload_fifo(h) & 0xFF;
}
/* The first read after the link comes up can be lost. */
static int ask(uint8_t c)
{
    int v = -1;
    for (int i = 0; i < 4 && v < 0; i++) v = ask_once(c);
    return v;
}

static void down(void)
{
    if (s_panel) esp_lcd_panel_del(s_panel);
    if (s_io) esp_lcd_panel_io_del(s_io);
    if (s_bus) esp_lcd_del_dsi_bus(s_bus);
    s_panel = NULL, s_io = NULL, s_bus = NULL;
}

/* The link, the panel after its reset, and black, with the video still. */
static bool up(const drive_t *d)
{
    down();
    s_cut = d->cut;
    esp_lcd_dsi_bus_config_t bus = {.num_data_lanes = 1, .lane_bit_rate_mbps = d->mbps};
    esp_lcd_dbi_io_config_t io = {.lcd_cmd_bits = 8, .lcd_param_bits = 8};
    lcd_color_format_t f = d->bits == 24 ? LCD_COLOR_FMT_RGB888 : LCD_COLOR_FMT_RGB565;
    esp_lcd_dpi_panel_config_t dpi = {
        .num_fbs = 2, .dpi_clk_src = MIPI_DSI_DPI_CLK_SRC_DEFAULT, .dpi_clock_freq_mhz = 13, .in_color_format = f,
        .video_timing = {.h_size = W, .v_size = H, .hsync_back_porch = 5, .hsync_pulse_width = 2, .hsync_front_porch = 7,
                         .vsync_back_porch = 5, .vsync_pulse_width = 2, .vsync_front_porch = 7}};
    esp_err_t e = esp_lcd_new_dsi_bus(&bus, &s_bus);
    if (!e) e = esp_lcd_new_panel_io_dbi(s_bus, &io, &s_io);
    if (!e) e = esp_lcd_new_panel_dpi(s_bus, &dpi, &s_panel);
    if (e) { printf("LINK %d bits at %d: %s\n", d->bits, d->mbps, esp_err_to_name(e)); return false; }
    esp_lcd_dpi_panel_get_frame_buffer(s_panel, 2, (void **)&s_fb[0], (void **)&s_fb[1]);
    MIPI_DSI_BRIDGE.dpi_rsv_dpi_data.dpi_rsv_data = 0;
    gpio_set_level(RESET, 0);
    ms(10);
    gpio_set_level(RESET, 1);
    ms(120);
    say(0xFE, (uint8_t[]){0}, 1);
    say(0x3A, (uint8_t[]){d->bits == 24 ? 0x77 : 0x55}, 1);
    say(0x35, (uint8_t[]){0}, 1);
    say(0x53, (uint8_t[]){0x20}, 1);
    say(0x51, (uint8_t[]){0}, 1);
    say(0x63, (uint8_t[]){0xFF}, 1);
    say(0x2A, (uint8_t[]){0, 0x16, 1, 0xAF}, 4);
    say(0x2B, (uint8_t[]){0, 0, 1, 0xF5}, 4);
    say(0x11, NULL, 0);
    ms(120);
    say(0x29, NULL, 0);
    ms(20);
    return true;
}

static void put(uint8_t *px, int bits, int i, int r, int g, int b)
{
    if (bits == 24) px[i * 3] = b, px[i * 3 + 1] = g, px[i * 3 + 2] = r;
    else ((uint16_t *)px)[i] = r >> 3 << 11 | g >> 2 << 5 | b >> 3;
}
static bool word(const unsigned char *m, int x, int y) { return m[y * 52 + x / 8] >> (x % 8) & 1; }

/* What degrades worst: a dark glow above, a dusk under it. */
static void glow(int x, int y, int h, int *c)
{
    int half = h / 2;
    if (y < half) {
        float dx = (x - W / 2) / 260.f, dy = (y - half * .75f) / 300.f, g = 1 - sqrtf(dx * dx + dy * dy);
        g = g > 0 ? g * sqrtf(g) : 0;
        c[0] = 12.5f + 38 * g, c[1] = 12.5f + 58 * g, c[2] = 16.5f + 120 * g;
    } else {
        float t = (float)y / h;
        c[0] = 28.5f + 208 * t, c[1] = 30.5f + 110 * t, c[2] = 78.5f + 18 * t;
    }
}

/* @label: -1 is none. @split: the left half as 16 bits have it. */
static void draw(uint8_t *px, int bits, int h, int picture, int label, bool split)
{
    uint32_t seed = 1;
    for (int y = 0; y < h; y++)
        for (int x = 0; x < W; x++) {
            int c[3] = {25, 25, 25};
            if (picture == 0) {
                glow(x, y, h, c);
                if (split && x < W / 2) {
                    c[0] = (c[0] & 0xF8) | c[0] >> 5;
                    c[1] = (c[1] & 0xFC) | c[1] >> 6;
                    c[2] = (c[2] & 0xF8) | c[2] >> 5;
                }
            } else if (picture == 1) {
                if (word(PAGE, x, y)) c[0] = c[1] = c[2] = 255;
            } else if (picture == 2) {
                seed = seed * 1664525 + 1013904223;
                c[0] = seed >> 24, c[1] = seed >> 16 & 255, c[2] = seed >> 8 & 255;
            } else if (picture == 3) c[0] = c[2] = x & 1 ? 0x5A : 0xA5, c[1] = x & 1 ? 0xA5 : 0x5A;
            else if (picture == 4) c[0] = c[1] = c[2] = 255;
            if (label >= 0 && y < LABEL_H) c[0] = c[1] = c[2] = word(LABEL[label], x, y) ? 255 : 0;
            /* The glass's own edge: a slipped picture shows at once. */
            if (label >= 0 && (!x || !y || x == W - 1 || y == h - 1)) c[0] = 255, c[1] = c[2] = 0;
            put(px, bits, y * W + x, c[0], c[1], c[2]);
        }
    esp_cache_msync(px, UP64(W * h * bits / 8), ESP_CACHE_MSYNC_FLAG_DIR_C2M);
}

static void start(void)
{
    esp_lcd_dpi_panel_event_callbacks_t cbs = {.on_frame_buf_complete = on_frame, .on_vsync = on_vsync};
    esp_lcd_dpi_panel_register_event_callbacks(s_panel, &cbs, NULL);
    ask(0x05); /* reading it clears it */
    s_stop = s_stopped = false;
    s_frames = s_underruns = s_missed = s_host = s_st0 = s_st1 = 0;
    esp_lcd_panel_init(s_panel);
    mipi_dsi_brg_ll_enable_interrupt(&MIPI_DSI_BRIDGE, MIPI_DSI_BRG_LL_EVENT_UNDERRUN, false);
    mipi_dsi_brg_ll_clear_interrupt_status(&MIPI_DSI_BRIDGE, MIPI_DSI_BRG_LL_EVENT_UNDERRUN);
    MIPI_DSI_HOST.int_msk0.val = 0x001FFFFF;
    MIPI_DSI_HOST.int_msk1.val = 0x00081FFF;
    say(0x51, (uint8_t[]){0xFF}, 1);
}
static void stop(void)
{
    s_stop = true;
    for (int i = 0; i < 100 && !s_stopped; i++) ms(1);
    if (!s_stopped) printf("LINK no vsync to stop in\n");
    MIPI_DSI_HOST.mode_cfg.cmd_video_mode = 1;
    ms(5);
}

/* Something else that wants the PSRAM all the time, as an app. */
static void busy(void *arg)
{
    uint8_t *a = heap_caps_malloc(1 << 20, MALLOC_CAP_SPIRAM), *b = heap_caps_malloc(1 << 20, MALLOC_CAP_SPIRAM);
    for (;;) {
        if (s_busy && a && b) memcpy(a, b, 1 << 20);
        else ms(5);
        taskYIELD();
    }
}

static void counts(const drive_t *d, const char *what, int us)
{
    int bad = ask(0x05), mode = ask(0x0E), f = s_frames;
    printf("LINK %d bits %d Mbps%s %s: frames %d fps %.2f panel_errors %d%s dsm %02x underruns %d missed %d host %d st0 %08x st1 %08x\n",
           d->bits, d->mbps, d->cut ? " cut" : "", what, f, f * 1e6 / us, bad & 0x7F, bad < 0 ? " (NO ANSWER)" : bad & 0x80 ? " (OVERFLOW)" : "",
           mode & 0xFF, (int)s_underruns, (int)s_missed, (int)s_host, (unsigned)s_st0, (unsigned)s_st1);
}

static void alone(int seconds)
{
    for (int i = 0; i < DRIVES; i++)
        for (int p = 0; p < CONFIG_BENCH_PICTURES; p++) {
            const drive_t *d = &DRIVE[i];
            if (!up(d)) continue;
            draw(s_fb[0], d->bits, H, p, -1, false);
            start();
            s_busy = true;
            int64_t t = esp_timer_get_time();
            ms(seconds * 1000);
            int us = esp_timer_get_time() - t;
            s_busy = false;
            stop();
            counts(d, PICTURE[p], us);
        }
}

static void copy(uint8_t *to, const uint8_t *from, int tall, int y, int bits)
{
    ppa_srm_color_mode_t cm = bits == 24 ? PPA_SRM_COLOR_MODE_RGB888 : PPA_SRM_COLOR_MODE_RGB565;
    ppa_srm_oper_config_t c = {
        .in = {.buffer = from, .pic_w = W, .pic_h = tall, .block_w = W, .block_h = H, .block_offset_y = y, .srm_cm = cm},
        .out = {.buffer = to, .buffer_size = UP64(W * H * bits / 8), .pic_w = W, .pic_h = H, .srm_cm = cm},
        .scale_x = 1, .scale_y = 1, .mode = PPA_TRANS_MODE_BLOCKING};
    esp_err_t e = ppa_do_scale_rotate_mirror(s_srm, &c);
    if (e) printf("PPA copy %d: %s\n", bits, esp_err_to_name(e));
}

/* A whole glass filled, copied and blended over, with the video running. */
static void accelerator(void)
{
    uint32_t *over = heap_caps_aligned_calloc(64, W * H, 4, MALLOC_CAP_SPIRAM);
    if (!over) { printf("PPA no memory\n"); return; }
    for (int i = 0; i < W * H; i++) over[i] = 0x40FFFFFF;
    esp_cache_msync(over, UP64(W * H * 4), ESP_CACHE_MSYNC_FLAG_DIR_C2M);
    for (int i = 0; i < 2; i++) {
        int bits = DRIVE[i].bits, n = 20;
        if (!up(&DRIVE[i])) continue;
        start();
        uint32_t size = UP64(W * H * bits / 8);
        esp_color_fourcc_t cm = bits == 24 ? (esp_color_fourcc_t)PPA_BLEND_COLOR_MODE_RGB888 : (esp_color_fourcc_t)PPA_BLEND_COLOR_MODE_RGB565;
        int64_t t = esp_timer_get_time();
        for (int k = 0; k < n; k++) {
            ppa_fill_oper_config_t c = {.out = {.buffer = s_fb[1], .buffer_size = size, .pic_w = W, .pic_h = H, .cm = cm},
                                        .fill_block_w = W, .fill_block_h = H, .fill_argb_color.val = 0xFF191919, .mode = PPA_TRANS_MODE_BLOCKING};
            esp_err_t e = ppa_do_fill(s_fill, &c);
            if (e && !k) printf("PPA fill: %s\n", esp_err_to_name(e));
        }
        int64_t t1 = esp_timer_get_time();
        for (int k = 0; k < n; k++) copy(s_fb[1], s_tall[bits == 24], TALL, 0, bits);
        int64_t t2 = esp_timer_get_time();
        for (int k = 0; k < n; k++) {
            ppa_blend_oper_config_t c = {
                .in_bg = {.buffer = s_fb[1], .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .cm = cm},
                .in_fg = {.buffer = over, .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .blend_cm = PPA_BLEND_COLOR_MODE_ARGB8888},
                .out = {.buffer = s_fb[1], .buffer_size = size, .pic_w = W, .pic_h = H, .cm = cm},
                .bg_alpha_update_mode = PPA_ALPHA_FIX_VALUE, .bg_alpha_fix_val = 255, .mode = PPA_TRANS_MODE_BLOCKING};
            esp_err_t e = ppa_do_blend(s_blend, &c);
            if (e && !k) printf("PPA blend: %s\n", esp_err_to_name(e));
        }
        int64_t t3 = esp_timer_get_time();
        printf("PPA %d bits, a whole glass: fill %d us, copy %d us, blend %d us\n", bits, (int)(t1 - t) / n, (int)(t2 - t1) / n, (int)(t3 - t2) / n);
        stop();
        counts(&DRIVE[i], "accelerator", (int)(t3 - t));
    }
    free(over);
}

static bool pressed(void)
{
    static bool was;
    bool p = !gpio_get_level(TOP), now = p && !was;
    was = p;
    return now;
}

/* Until the top button, or @s seconds. */
static void person(int view, int s)
{
    static const drive_t HOW[] = {{24, 480}, {24, 480}, {24, 480}, {24, 500}, {16, 480}};
    const drive_t *d = &HOW[view];
    if (!up(d)) return;
    if (view == 1) {
        draw(s_fb[0], 24, H, -1, 5, false);
        start();
        ms(3000);
        stop();
        up(d);
    }
    if (view == 1) copy(s_fb[0], s_tall[1], TALL, 0, 24);
    else draw(s_fb[0], d->bits, H, view == 0 ? 0 : 1, view ? view - 1 : 0, view == 0);
    start();
    printf("SHOW %d %d bits %d Mbps\n", view, d->bits, d->mbps);
    int64_t from = esp_timer_get_time();
    int n = 0, back = 1;
    while (!pressed() && esp_timer_get_time() - from < s * 1000000LL) {
        if (view != 1) { ms(10); continue; }
        int range = TALL - H, y = n * 2 % (2 * range);
        copy(s_fb[back], s_tall[1], TALL, y < range ? y : 2 * range - y, 24);
        esp_lcd_panel_draw_bitmap(s_panel, 0, 0, W, H, s_fb[back]);
        uint32_t f = s_frames;
        int64_t give_up = esp_timer_get_time() + 100000;
        while (s_frames == f && esp_timer_get_time() < give_up) taskYIELD();
        back ^= 1;
        n++;
    }
    int us = esp_timer_get_time() - from;
    if (view == 1) printf("SHOW moving: %.2f pictures a second drawn\n", n * 1e6 / us);
    stop();
    counts(d, "shown", us);
}

void app_main(void)
{
    ms(4000); /* for run.py to be listening */
    i2c_master_bus_handle_t bus;
    i2c_master_bus_config_t c = {.i2c_port = I2C_NUM_0, .sda_io_num = 4, .scl_io_num = 5, .clk_source = I2C_CLK_SRC_DEFAULT,
                                 .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_device_config_t x = {.dev_addr_length = I2C_ADDR_BIT_LEN_7, .device_address = 0x20, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_new_master_bus(&c, &bus));
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &x, &s_exp));
    /* P7, the panel's supply; the others stay inputs. */
    i2c_master_transmit(s_exp, (uint8_t[]){1, 0xFF}, 2, 20);
    i2c_master_transmit(s_exp, (uint8_t[]){3, 0x7F}, 2, 20);
    gpio_reset_pin(TOP);
    gpio_set_direction(TOP, GPIO_MODE_INPUT);
    gpio_set_level(RESET, 0);
    gpio_set_direction(RESET, GPIO_MODE_OUTPUT);
    ms(20);
    esp_ldo_channel_config_t ldo = {.chan_id = 3, .voltage_mv = 2500};
    ESP_ERROR_CHECK(esp_ldo_acquire_channel(&ldo, &s_ldo));
    printf("LINK bench: %d KB of PSRAM free\n", (int)(heap_caps_get_free_size(MALLOC_CAP_SPIRAM) / 1024));
    ESP_ERROR_CHECK(ppa_register_client(&(ppa_client_config_t){.oper_type = PPA_OPERATION_SRM}, &s_srm));
    ESP_ERROR_CHECK(ppa_register_client(&(ppa_client_config_t){.oper_type = PPA_OPERATION_FILL}, &s_fill));
    ESP_ERROR_CHECK(ppa_register_client(&(ppa_client_config_t){.oper_type = PPA_OPERATION_BLEND}, &s_blend));
    for (int i = 0; i < 2; i++) {
        int bits = i ? 24 : 16;
        s_tall[i] = heap_caps_aligned_calloc(64, 1, UP64(W * TALL * bits / 8), MALLOC_CAP_SPIRAM);
        draw(s_tall[i], bits, TALL, 0, -1, false);
    }
    xTaskCreatePinnedToCore(busy, "busy", 4096, NULL, 1, NULL, 1);
    if (up(&DRIVE[0])) {
        draw(s_fb[0], 16, H, -1, 4, false);
        start();
        ms(3000);
        stop(); /* the panel keeps it until the next way */
    }
    alone(CONFIG_BENCH_SECONDS);
    accelerator();
    for (int r = 0; r < CONFIG_BENCH_ROUNDS; r++)
        for (int v = 0; v < 5; v++) person(v, CONFIG_BENCH_SHOWN);
    down();
    printf("BENCH done\n");
}
