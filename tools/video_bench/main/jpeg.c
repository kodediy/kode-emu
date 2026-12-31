/* The JPEG codec: in each format that it takes, and out in each that it gives. */
#include "bench.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "driver/jpeg_decode.h"
#include "driver/jpeg_encode.h"
#include "esp_timer.h"

static size_t s_len;

/* On average, in hundredths of a level: a JPEG is never exact. */
static int average(int64_t sum, int n)
{
    return (int)(sum * 100 / n);
}

static uint8_t contrast(int v)
{
    int const c = (v - 16) * 298 / 256;
    return (uint8_t)(c < 0 ? 0 : c > 255 ? 255 : c);
}

static void encode(jpeg_encoder_handle_t enc, jpeg_enc_input_format_t from, jpeg_down_sampling_type_t sub,
                   const uint8_t *in, size_t size, uint8_t *jpg, size_t room, const char *what)
{
    jpeg_encode_cfg_t const cfg = {.width = W, .height = H, .src_type = from, .sub_sample = sub, .image_quality = 90};
    uint32_t len = 0;
    int64_t const t = esp_timer_get_time();
    esp_err_t const e = jpeg_encoder_process(enc, &cfg, in, size, jpg, room, &len);
    int64_t const us = esp_timer_get_time() - t;
    if (e != ESP_OK) {
        printf("%s: %s\n", what, esp_err_to_name(e));
    }
    /* Whole: its start and its end, and small. */
    bool const right = e == ESP_OK && len > 500 && len < W * H && jpg[0] == 0xff && jpg[1] == 0xd8 && jpg[len - 2] == 0xff && jpg[len - 1] == 0xd9;
    s_len = right ? len : 0;
    printf("%u bytes\n", (unsigned)len);
    verdict(what, right ? 0 : -1, 0, us);
}

static void decode(jpeg_decoder_handle_t dec, jpeg_dec_output_format_t to, const uint8_t *jpg, uint8_t *out, size_t room, const char *what)
{
    jpeg_decode_cfg_t const cfg = {.output_format = to, .rgb_order = JPEG_DEC_RGB_ELEMENT_ORDER_BGR, .conv_std = JPEG_YUV_RGB_CONV_STD_BT601};
    uint32_t len = 0;
    memset(out, 0, room);
    int64_t const t = esp_timer_get_time();
    esp_err_t const e = s_len ? jpeg_decoder_process(dec, &cfg, jpg, s_len, out, room, &len) : ESP_FAIL;
    int64_t const us = esp_timer_get_time() - t;
    if (e != ESP_OK) {
        printf("%s: %s\n", what, esp_err_to_name(e));
        verdict(what, -1, 0, us);
        return;
    }
    int64_t sum = 0;
    int n = 0;
    for (int y = 0; y < H; y++) {
        for (int x = 0; x < W; x++) {
            int const i = y * W + x;
            rgb_t const want = picture(x, y);
            int const luma = (299 * want.r + 587 * want.g + 114 * want.b) / 1000;
            if (to == JPEG_DECODE_OUT_FORMAT_RGB888 || to == JPEG_DECODE_OUT_FORMAT_RGB565) {
                rgb_t const got = to == JPEG_DECODE_OUT_FORMAT_RGB565 ? from_565(((uint16_t *)out)[i])
                                                                        : (rgb_t){out[3 * i + 2], out[3 * i + 1], out[3 * i]};
                /* The driver has its colours from Y, U and V as if they went from 16 to
                 * 235, and a JPEG's go from 0 to 255: more contrast than there was. */
                rgb_t const seen = {contrast(want.r), contrast(want.g), contrast(want.b)};
                sum += abs(got.r - seen.r) + abs(got.g - seen.g) + abs(got.b - seen.b);
                n += 3;
            } else if (to == JPEG_DECODE_OUT_FORMAT_GRAY) {
                sum += abs(out[i] - luma);
                n++;
            } else {
                /* Where its Y is: YUV444 as V U Y, YUV422 as U Y V Y, YUV420 as U Y Y and V Y Y. */
                int const at = to == JPEG_DECODE_OUT_FORMAT_YUV444   ? 3 * i + 2
                               : to == JPEG_DECODE_OUT_FORMAT_YUV422 ? 2 * i + 1
                                                                       : (y * W + (x & ~1)) * 3 / 2 + 1 + (x & 1);
                sum += abs(out[at] - luma);
                n++;
            }
        }
    }
    verdict(what, average(sum, n), 400, us);
}

void try_jpeg(void)
{
    jpeg_encoder_handle_t enc;
    jpeg_decoder_handle_t dec;
    jpeg_encode_engine_cfg_t const ec = {.timeout_ms = 200};
    jpeg_decode_engine_cfg_t const dc = {.timeout_ms = 200};
    ESP_ERROR_CHECK(jpeg_new_encoder_engine(&ec, &enc));
    ESP_ERROR_CHECK(jpeg_new_decoder_engine(&dc, &dec));
    size_t const room = W * H * 3;
    uint8_t *const in = buffer(room), *const jpg = buffer(room), *const out = buffer(room);

    for (int i = 0; i < W * H; i++) {
        rgb_t const c = picture(i % W, i / W);
        in[i] = (uint8_t)((299 * c.r + 587 * c.g + 114 * c.b) / 1000);
    }
    encode(enc, JPEG_ENCODE_IN_FORMAT_GRAY, JPEG_DOWN_SAMPLING_GRAY, in, W * H, jpg, room, "jpeg from grey");
    decode(dec, JPEG_DECODE_OUT_FORMAT_GRAY, jpg, out, room, "jpeg grey to grey");

    for (int i = 0; i < W * H; i++) {
        ((uint16_t *)in)[i] = to_565(picture(i % W, i / W));
    }
    encode(enc, JPEG_ENCODE_IN_FORMAT_RGB565, JPEG_DOWN_SAMPLING_YUV420, in, W * H * 2, jpg, room, "jpeg 420 from 565");
    decode(dec, JPEG_DECODE_OUT_FORMAT_RGB565, jpg, out, room, "jpeg 420 to 565");
    decode(dec, JPEG_DECODE_OUT_FORMAT_YUV420, jpg, out, room, "jpeg 420 to yuv420 (Y)");

    for (int i = 0; i < W * H; i++) {
        rgb_t const c = picture(i % W, i / W);
        in[3 * i] = c.b;
        in[3 * i + 1] = c.g;
        in[3 * i + 2] = c.r;
    }
    encode(enc, JPEG_ENCODE_IN_FORMAT_RGB888, JPEG_DOWN_SAMPLING_YUV422, in, W * H * 3, jpg, room, "jpeg 422 from 888");
    decode(dec, JPEG_DECODE_OUT_FORMAT_RGB888, jpg, out, room, "jpeg 422 to 888");
    decode(dec, JPEG_DECODE_OUT_FORMAT_YUV422, jpg, out, room, "jpeg 422 to yuv422 (Y)");
    encode(enc, JPEG_ENCODE_IN_FORMAT_RGB888, JPEG_DOWN_SAMPLING_YUV444, in, W * H * 3, jpg, room, "jpeg 444 from 888");
    decode(dec, JPEG_DECODE_OUT_FORMAT_RGB888, jpg, out, room, "jpeg 444 to 888");
    decode(dec, JPEG_DECODE_OUT_FORMAT_YUV444, jpg, out, room, "jpeg 444 to yuv444 (Y)");

    ESP_ERROR_CHECK(jpeg_del_encoder_engine(enc));
    ESP_ERROR_CHECK(jpeg_del_decoder_engine(dec));
    free(in);
    free(jpg);
    free(out);
}
