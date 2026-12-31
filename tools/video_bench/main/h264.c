/* The H.264 encoder, from each format it takes, read back by the decoder that
 * comes with its driver, which the processor runs. */
#include "bench.h"

#include <stdio.h>
#include <stdlib.h>
#include <sys/param.h>

#include "esp_h264_alloc.h"
#include "esp_h264_dec.h"
#include "esp_h264_dec_sw.h"
#include "esp_h264_enc_single.h"
#include "esp_h264_enc_single_hw.h"
#include "esp_timer.h"

#define FRAMES 4

/* The picture @moved pixels to the left. */
static void draw(uint8_t *in, esp_h264_raw_format_t as, int moved)
{
    for (int y = 0; y < H; y++) {
        for (int x = 0; x < W; x++) {
            int const i = y * W + x;
            rgb_t const c = picture((x + moved) % W, y);
            int l, u, v;
            to_yuv(c, &l, &u, &v);
            if (as == ESP_H264_RAW_FMT_BGR888) {
                in[3 * i] = c.b;
                in[3 * i + 1] = c.g;
                in[3 * i + 2] = c.r;
            } else if (as == ESP_H264_RAW_FMT_RGB565_LE) {
                ((uint16_t *)in)[i] = to_565(c);
            } else if (as == ESP_H264_RAW_FMT_GREY) {
                in[i] = (uint8_t)l;
            } else {
                int const pair = (y * W + (x & ~1)) * 3 / 2;
                in[pair] = (uint8_t)(y & 1 ? v : u);
                in[pair + 1 + (x & 1)] = (uint8_t)l;
            }
        }
    }
}

static void one(esp_h264_raw_format_t as, int bytes_x2, const char *name)
{
    esp_h264_enc_cfg_hw_t const cfg = {
        .pic_type = as, .gop = 30, .fps = 30, .res = {.width = W, .height = H}, .rc = {.bitrate = W * H * 30 / 4, .qp_min = 20, .qp_max = 30},
    };
    esp_h264_dec_cfg_sw_t const dcfg = {.pic_type = ESP_H264_RAW_FMT_I420};
    esp_h264_enc_handle_t enc = NULL;
    esp_h264_dec_handle_t dec = NULL;
    size_t const in_size = W * H * bytes_x2 / 2, out_size = W * H * 2;
    uint8_t *const in = buffer(in_size), *const out = buffer(out_size);
    char what[48];
    snprintf(what, sizeof what, "h264 from %s", name);
    esp_h264_err_t e = esp_h264_enc_hw_new(&cfg, &enc);
    e = e ? e : esp_h264_enc_open(enc);
    e = e ? e : esp_h264_dec_sw_new(&dcfg, &dec);
    e = e ? e : esp_h264_dec_open(dec);
    if (e != ESP_H264_ERR_OK) {
        printf("%s: does not open: %d\n", what, e);
        verdict(what, -1, 0, 0);
        return;
    }
    /* The encoder makes its own Y from RGB, and nothing says from 16 to 235 or
     * from 0 to 255: either will do. */
    int64_t us = 0, sum = 0, sum_full = 0;
    int shown = 0, worst_type = 0;
    unsigned total = 0;
    for (int f = 0; f < FRAMES; f++) {
        draw(in, as, 4 * f);
        esp_h264_enc_in_frame_t const src = {.raw_data = {.buffer = in, .len = in_size}, .pts = (uint32_t)f * 3000};
        esp_h264_enc_out_frame_t enced = {.raw_data = {.buffer = out, .len = out_size}};
        int64_t const t = esp_timer_get_time();
        e = esp_h264_enc_process(enc, (esp_h264_enc_in_frame_t *)&src, &enced);
        us += esp_timer_get_time() - t;
        if (e != ESP_H264_ERR_OK) {
            printf("%s: frame %d: %d\n", what, f, e);
            break;
        }
        total += enced.length;
        worst_type |= f == 0 && enced.frame_type != ESP_H264_FRAME_TYPE_IDR;
        esp_h264_dec_in_frame_t bits = {.raw_data = {.buffer = out, .len = enced.length}};
        while (bits.raw_data.len) {
            esp_h264_dec_out_frame_t pic = {0};
            e = esp_h264_dec_process(dec, &bits, &pic);
            if (e != ESP_H264_ERR_OK || !bits.consume) {
                break;
            }
            bits.raw_data.buffer += bits.consume;
            bits.raw_data.len -= bits.consume;
            if (pic.out_size) {
                shown++;
                for (int i = 0; i < W * H; i++) {
                    int l, u, v;
                    to_yuv(picture((i % W + 4 * f) % W, i / W), &l, &u, &v);
                    sum += abs(pic.outbuf[i] - l);
                    sum_full += abs(pic.outbuf[i] - (l - 16) * 255 / 219);
                }
            }
        }
    }
    printf("%u bytes, %d of %d frames read back, the first %s\n", total, shown, FRAMES, worst_type ? "NOT whole" : "whole");
    verdict(what, shown == FRAMES && !worst_type ? (int)(MIN(sum, sum_full) * 100 / (W * H * FRAMES)) : -1, 400, us / FRAMES);
    esp_h264_enc_close(enc);
    esp_h264_enc_del(enc);
    esp_h264_dec_close(dec);
    esp_h264_dec_del(dec);
    free(in);
    free(out);
}

void try_h264(void)
{
    one(ESP_H264_RAW_FMT_O_UYY_E_VYY, 3, "yuv420");
    one(ESP_H264_RAW_FMT_BGR888, 6, "888");
    one(ESP_H264_RAW_FMT_RGB565_LE, 4, "565");
    one(ESP_H264_RAW_FMT_GREY, 2, "grey");
}
