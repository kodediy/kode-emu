/* PPA: scale, rotate, mirror, colours, blend, colour key and fill. */
#include "bench.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/param.h>

#include "driver/ppa.h"
#include "esp_timer.h"

static ppa_client_handle_t client(ppa_operation_t what)
{
    ppa_client_handle_t c;
    ppa_client_config_t const cfg = {.oper_type = what};
    ESP_ERROR_CHECK(ppa_register_client(&cfg, &c));
    return c;
}

static int worse(int worst, rgb_t a, rgb_t b)
{
    int const off[3] = {abs(a.r - b.r), abs(a.g - b.g), abs(a.b - b.b)};
    for (int i = 0; i < 3; i++) {
        worst = off[i] > worst ? off[i] : worst;
    }
    return worst;
}

static rgb_t at_565(const uint16_t *p, int i)
{
    return from_565(p[i]);
}

static rgb_t at_888(const uint8_t *p, int i)
{
    return (rgb_t){p[3 * i + 2], p[3 * i + 1], p[3 * i]};
}

/* A whole number of times bigger, turned @turn quarters against the clock,
 * mirrored: where each pixel of the output comes from. */
static void srm(ppa_client_handle_t c, const uint16_t *in, uint16_t *out, int turn, int scale, bool mx, bool my)
{
    int const w = (turn & 1 ? H : W) * scale, h = (turn & 1 ? W : H) * scale;
    ppa_srm_oper_config_t const op = {
        .in = {.buffer = in, .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .srm_cm = PPA_SRM_COLOR_MODE_RGB565},
        .out = {.buffer = out, .buffer_size = (w * h * 2 + 127) & ~127, .pic_w = w, .pic_h = h, .srm_cm = PPA_SRM_COLOR_MODE_RGB565},
        .rotation_angle = (ppa_srm_rotation_angle_t)turn,
        .scale_x = scale, .scale_y = scale, .mirror_x = mx, .mirror_y = my,
        .mode = PPA_TRANS_MODE_BLOCKING,
    };
    char what[48];
    snprintf(what, sizeof what, "ppa turn %d x%d mirror %d%d", turn * 90, scale, mx, my);
    int64_t const t = esp_timer_get_time();
    esp_err_t const e = ppa_do_scale_rotate_mirror(c, &op);
    int64_t const us = esp_timer_get_time() - t;
    int bad = 0;
    for (int y = 0; y < h && e == ESP_OK; y++) {
        for (int x = 0; x < w; x++) {
            /* Turned first, and then mirrored. */
            int const ox = (mx ? w - 1 - x : x) / scale, oy = (my ? h - 1 - y : y) / scale;
            int sx, sy;
            switch (turn) {
            case 0: sx = ox; sy = oy; break;
            case 1: sx = W - 1 - oy; sy = ox; break;
            case 2: sx = W - 1 - ox; sy = H - 1 - oy; break;
            default: sx = oy; sy = H - 1 - ox; break;
            }
            /* Bigger, it smooths: each pixel is between its neighbours. */
            if (scale == 1) {
                bad += out[y * w + x] != in[sy * W + sx];
            } else {
                rgb_t low = {255, 255, 255}, high = {0, 0, 0};
                rgb_t const got = at_565(out, y * w + x);
                for (int n = 0; n < 9; n++) {
                    int const nx = sx + n % 3 - 1, ny = sy + n / 3 - 1;
                    if (nx >= 0 && nx < W && ny >= 0 && ny < H) {
                        rgb_t const p = at_565(in, ny * W + nx);
                        low = (rgb_t){MIN(low.r, p.r), MIN(low.g, p.g), MIN(low.b, p.b)};
                        high = (rgb_t){MAX(high.r, p.r), MAX(high.g, p.g), MAX(high.b, p.b)};
                    }
                }
                bad += got.r < low.r || got.r > high.r || got.g < low.g || got.g > high.g || got.b < low.b || got.b > high.b;
            }
        }
    }
    verdict(what, e == ESP_OK ? bad : -1, 0, us);
}

/* From one colour format to another: @size is a pixel's bytes. */
static void convert(ppa_client_handle_t c, const void *in, ppa_srm_color_mode_t from, void *out,
                    ppa_srm_color_mode_t to, int bytes, bool half, const char *what)
{
    ppa_srm_oper_config_t const op = {
        .in = {.buffer = in, .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .srm_cm = from},
        .out = {.buffer = out, .buffer_size = (W * H * bytes / (half ? 2 : 1) + 127) & ~127, .pic_w = W, .pic_h = H, .srm_cm = to,
                .yuv_range = PPA_COLOR_RANGE_LIMIT, .yuv_std = PPA_COLOR_CONV_STD_RGB_YUV_BT601},
        .scale_x = 1, .scale_y = 1, .mode = PPA_TRANS_MODE_BLOCKING,
    };
    int64_t const t = esp_timer_get_time();
    esp_err_t const e = ppa_do_scale_rotate_mirror(c, &op);
    int64_t const us = esp_timer_get_time() - t;
    if (e != ESP_OK) {
        printf("%s: %s\n", what, esp_err_to_name(e));
        verdict(what, -1, 0, us);
        return;
    }
    int worst = 0;
    const uint8_t *const o = out;
    for (int y = 0; y < H; y++) {
        for (int x = 0; x < W; x++) {
            int const i = y * W + x;
            rgb_t const want = picture(x, y);
            if (to == PPA_SRM_COLOR_MODE_RGB888) {
                worst = worse(worst, at_888(o, i), want);
            } else if (to == PPA_SRM_COLOR_MODE_RGB565) {
                worst = worse(worst, at_565(out, i), want);
            } else if (to == PPA_SRM_COLOR_MODE_ARGB8888) {
                worst = worse(worst, (rgb_t){o[4 * i + 2], o[4 * i + 1], o[4 * i]}, want);
                worst = o[4 * i + 3] != 255 ? 255 : worst;
            } else { /* O_UYY_E_VYY: a line of U Y Y and a line of V Y Y */
                int ey, eu, ev;
                to_yuv(want, &ey, &eu, &ev);
                int const got = o[(y * W + (x & ~1)) * 3 / 2 + 1 + (x & 1)];
                worst = abs(got - ey) > worst ? abs(got - ey) : worst;
            }
        }
    }
    /* A 565 has lost up to 7 levels. */
    verdict(what, worst, from == PPA_SRM_COLOR_MODE_RGB565 || to == PPA_SRM_COLOR_MODE_RGB565 ? 8 : 4, us);
}

static void blend(const uint8_t *bg888)
{
    ppa_client_handle_t const c = client(PPA_OPERATION_BLEND);
    uint8_t *const fg = buffer(W * H * 4), *const out = buffer(W * H * 3);
    for (int i = 0; i < W * H; i++) {
        fg[4 * i] = 10;
        fg[4 * i + 1] = 200;
        fg[4 * i + 2] = 90;
        fg[4 * i + 3] = (uint8_t)(i % W);
    }
    ppa_blend_oper_config_t op = {
        .in_bg = {.buffer = bg888, .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .blend_cm = PPA_BLEND_COLOR_MODE_RGB888},
        .in_fg = {.buffer = fg, .pic_w = W, .pic_h = H, .block_w = W, .block_h = H, .blend_cm = PPA_BLEND_COLOR_MODE_ARGB8888},
        .out = {.buffer = out, .buffer_size = (W * H * 3 + 127) & ~127, .pic_w = W, .pic_h = H, .blend_cm = PPA_BLEND_COLOR_MODE_RGB888},
        .mode = PPA_TRANS_MODE_BLOCKING,
    };
    for (int key = 0; key < 2; key++) {
        op.bg_ck_en = key;
        op.bg_ck_rgb_low_thres = (color_pixel_rgb888_data_t){.r = 250, .g = 30, .b = 60};
        op.bg_ck_rgb_high_thres = op.bg_ck_rgb_low_thres;
        int64_t const t = esp_timer_get_time();
        esp_err_t const e = ppa_do_blend(c, &op);
        int64_t const us = esp_timer_get_time() - t;
        int worst = e == ESP_OK ? 0 : -1;
        for (int i = 0; i < W * H && worst >= 0; i++) {
            rgb_t const b = picture(i % W, i / W);
            int const a = i % W;
            bool const keyed = key && b.r == 250 && b.g == 30 && b.b == 60;
            /* With only the background in its key's range, it is what is seen. */
            rgb_t const want = keyed ? b : (rgb_t){(uint8_t)((90 * a + b.r * (255 - a)) / 255),
                                                                         (uint8_t)((200 * a + b.g * (255 - a)) / 255),
                                                                         (uint8_t)((10 * a + b.b * (255 - a)) / 255)};
            worst = worse(worst, at_888(out, i), want);
        }
        verdict(key ? "ppa blend, a colour keyed" : "ppa blend by alpha", worst, 3, us);
    }
    free(fg);
    free(out);
    ESP_ERROR_CHECK(ppa_unregister_client(c));
}

static void fill(void)
{
    ppa_client_handle_t const c = client(PPA_OPERATION_FILL);
    uint16_t *const out = buffer(W * H * 2);
    ppa_fill_oper_config_t const op = {
        .out = {.buffer = out, .buffer_size = (W * H * 2 + 127) & ~127, .pic_w = W, .pic_h = H, .block_offset_x = 10, .block_offset_y = 20,
                .fill_cm = PPA_FILL_COLOR_MODE_RGB565},
        .fill_block_w = 50, .fill_block_h = 30,
        .fill_argb_color = {.a = 255, .r = 255, .g = 128, .b = 0}, .mode = PPA_TRANS_MODE_BLOCKING,
    };
    int64_t const t = esp_timer_get_time();
    esp_err_t const e = ppa_do_fill(c, &op);
    int64_t const us = esp_timer_get_time() - t;
    int bad = e == ESP_OK ? 0 : -1;
    for (int i = 0; i < W * H && bad >= 0; i++) {
        int const x = i % W, y = i / W;
        bool const in = x >= 10 && x < 60 && y >= 20 && y < 50;
        bad += out[i] != (in ? to_565((rgb_t){255, 128, 0}) : 0);
    }
    verdict("ppa fill a block", bad, 0, us);
    free(out);
    ESP_ERROR_CHECK(ppa_unregister_client(c));
}

void try_ppa(void)
{
    uint16_t *const in = buffer(W * H * 2), *const out = buffer(W * H * 8);
    uint8_t *const in888 = buffer(W * H * 3);
    for (int i = 0; i < W * H; i++) {
        rgb_t const c = picture(i % W, i / W);
        in[i] = to_565(c);
        in888[3 * i] = c.b;
        in888[3 * i + 1] = c.g;
        in888[3 * i + 2] = c.r;
    }
    ppa_client_handle_t const c = client(PPA_OPERATION_SRM);
    for (int turn = 0; turn < 4; turn++) {
        srm(c, in, out, turn, 1, false, false);
    }
    srm(c, in, out, 0, 1, true, false);
    srm(c, in, out, 0, 1, false, true);
    srm(c, in, out, 1, 1, true, false);
    srm(c, in, out, 0, 2, false, false);
    convert(c, in, PPA_SRM_COLOR_MODE_RGB565, out, PPA_SRM_COLOR_MODE_RGB888, 3, false, "ppa 565 to 888");
    convert(c, in888, PPA_SRM_COLOR_MODE_RGB888, out, PPA_SRM_COLOR_MODE_RGB565, 2, false, "ppa 888 to 565");
    convert(c, in888, PPA_SRM_COLOR_MODE_RGB888, out, PPA_SRM_COLOR_MODE_ARGB8888, 4, false, "ppa 888 to 8888");
    convert(c, in888, PPA_SRM_COLOR_MODE_RGB888, out, PPA_SRM_COLOR_MODE_YUV420, 3, true, "ppa 888 to yuv420 (Y)");
    ESP_ERROR_CHECK(ppa_unregister_client(c));
    blend(in888);
    fill();
    free(in);
    free(in888);
    free(out);
}
