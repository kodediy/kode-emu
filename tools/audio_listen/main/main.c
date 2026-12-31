// The Kode Dot's sound three ways, to be heard: as it is, evened by the codec's
// own equalizer and evened by software, each as loud as the others (sounds.py).
// With MOST_LOUD, each as loud as it can be: by software, and by software with a
// limiter.
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "driver/i2s_std.h"
#include "driver/usb_serial_jtag.h"
#include "driver/usb_serial_jtag_vfs.h"
#include "esp_event.h"
#include "esp_heap_caps.h"
#include "esp_hosted.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "glass.h"
#include "sounds.h"

#define AMP 4 // the C5's pin that turns the amplifier on
#define TOP 35
#define GLASS_RESET 7
#define PIECES (int)(sizeof LONG / sizeof *LONG)
#define BANDS (int)(sizeof SOFT / sizeof *SOFT)
#ifdef MOST_LOUD
enum { AS_IT_IS, SOFT_EQ, SOFT_LIMITED, WAYS, CHIP_EQ };
#define GAINS MOST
#define FIRST SOFT_EQ
#define DOWN_DB 18
#else
enum { AS_IT_IS, CHIP_EQ, SOFT_EQ, WAYS, SOFT_LIMITED };
#define GAINS GAIN
#define FIRST AS_IT_IS
#define DOWN_DB 0
#endif

static i2c_master_dev_handle_t s_codec, s_exp;
static i2s_chan_handle_t s_tx, s_rx;
static const int16_t *s_sounds;
static volatile bool s_again; // from its beginning
static volatile int s_way = FIRST, s_piece, s_down_db = DOWN_DB;

static void w(uint8_t reg, uint8_t val)
{
    esp_err_t e = i2c_master_transmit(s_codec, (uint8_t[]){reg, val}, 2, 100);
    if (e) printf("E codec %02x %s\n", reg, esp_err_to_name(e));
}

static void codec(void)
{
    // As esp_codec_dev leaves it, with MCLK of 256 a frame; the volume at 0 dB.
    static const uint8_t set[][2] = {{0x00, 0x1F}, {0x00, 0x00}, {0x00, 0x80}, {0x01, 0x3F}, {0x02, 0x00}, {0x03, 0x10}, {0x04, 0x10},
        {0x05, 0x00}, {0x06, 0x03}, {0x07, 0x00}, {0x08, 0xFF}, {0x09, 0x0C}, {0x0A, 0x0C}, {0x0B, 0x00}, {0x0C, 0x00},
        {0x10, 0x1F}, {0x11, 0x7F}, {0x0D, 0x01}, {0x0E, 0x02}, {0x12, 0x00}, {0x13, 0x10}, {0x14, 0x14}, {0x15, 0x00},
        {0x16, 0x00}, {0x17, 0xBF}, {0x1B, 0x0A}, {0x1C, 0x6A}, {0x31, 0x00}, {0x32, 0xBF},
        {0x34, 0x00}, {0x37, 0x08}, {0x44, 0x08}, {0x45, 0x00}};
    for (int i = 0; i < sizeof set / 2; i++) w(set[i][0], set[i][1]);
    for (int i = 0; i < 3; i++)
        for (int b = 0; b < 4; b++) w(0x38 + 4 * i + b, CHIP[i] >> (24 - 8 * b));
}

static void i2s_up(void)
{
    i2s_chan_config_t c = I2S_CHANNEL_DEFAULT_CONFIG(0, I2S_ROLE_MASTER);
    c.auto_clear = true; c.dma_desc_num = 6; c.dma_frame_num = 240;
    ESP_ERROR_CHECK(i2s_new_channel(&c, &s_tx, &s_rx));
    i2s_std_config_t s = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(48000),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = 36, .bclk = 34, .ws = 37, .dout = 38, .din = 33},
    };
    ESP_ERROR_CHECK(i2s_channel_init_std_mode(s_tx, &s));
    ESP_ERROR_CHECK(i2s_channel_init_std_mode(s_rx, &s));
    ESP_ERROR_CHECK(i2s_channel_enable(s_rx));
    ESP_ERROR_CHECK(i2s_channel_enable(s_tx));
}

#define AHEAD 240
// The gain is down before the peak comes, 5 ms of them, and back slowly.
static float limited(float x)
{
    static float late[AHEAD], gains[AHEAD], sum;
    static float gain = 1;
    static int at, hold;
    if (!sum) for (int i = 0; i < AHEAD; i++) sum += gains[i] = 1;
    float need = fabsf(x) > 0.98f ? 0.98f / fabsf(x) : 1;
    if (need <= gain) { gain = need; hold = AHEAD; }
    else if (hold) hold--;
    else gain += (1 - gain) / 3840;
    late[at] = x;
    sum += gain - gains[at];
    gains[at] = gain;
    if (++at == AHEAD) {
        at = 0;
        sum = 0; // or what floats drop adds up
        for (int i = 0; i < AHEAD; i++) sum += gains[i];
    }
    return late[at] * sum / AHEAD;
}

// What was asked for comes in as silence: down in 10 ms, 60 ms of nothing, more
// than the DMA holds, and up again. All the changes sound the same.
static void play(void *arg)
{
    static int16_t out[480];
    static float held[BANDS][2];
    int way = -1, piece = 0, at = 0, still = 0;
    float ramp = 0, volume = 1;
    const int16_t *from = s_sounds;
    for (;;) {
        bool change = way != s_way || piece != s_piece || s_again;
        if (change && ramp == 0 && ++still > 12) {
            if (piece != s_piece || way < 0 || s_again) {
                piece = s_piece; at = 0; from = s_sounds;
                for (int i = 0; i < piece; i++) from += LONG[i];
            }
            way = s_way; still = 0; s_again = false;
            w(0x37, way == CHIP_EQ ? 0x00 : 0x08);
            memset(held, 0, sizeof held);
            change = false;
            printf("LISTEN way %d piece %d\n", way, piece);
        }
        float aim = powf(10, s_down_db / -20.0f);
        for (int i = 0; i < 240; i++) {
            float x = 0;
            ramp = change ? fmaxf(0, ramp - 1 / 480.0f) : fminf(1, ramp + 1 / 480.0f);
            if (ramp > 0) {
                x = from[at] / 32768.0f * GAINS[piece][way];
                if (++at == LONG[piece]) at = 0;
                for (int b = 0; (way == SOFT_EQ || way == SOFT_LIMITED) && b < BANDS; b++) {
                    const float *c = SOFT[b];
                    float y = c[0] * x + held[b][0];
                    held[b][0] = c[1] * x - c[3] * y + held[b][1];
                    held[b][1] = c[2] * x - c[4] * y;
                    x = y;
                }
                if (way == SOFT_LIMITED) x = limited(x);
            }
            volume += (aim - volume) / 480;
            out[2 * i] = out[2 * i + 1] = lrintf(32767 * fmaxf(-1, fminf(1, x * ramp * volume)));
        }
        size_t moved;
        i2s_channel_write(s_tx, out, sizeof out, &moved, portMAX_DELAY);
    }
}

#ifdef INSIDE
extern const uint8_t inside[] asm("_binary_sounds_pcm_start");
static bool load(int bytes) { s_sounds = (const int16_t *)inside; return true; }
static int asked(void) { return getchar(); }
#else
// From run.py, a part at a time and each answered, so that none is lost.
static bool load(int bytes)
{
    uint8_t *to = heap_caps_malloc(bytes, MALLOC_CAP_SPIRAM);
    if (!to) { printf("E no PSRAM\n"); return false; }
    usb_serial_jtag_driver_config_t c = {.rx_buffer_size = 4352, .tx_buffer_size = 256};
    ESP_ERROR_CHECK(usb_serial_jtag_driver_install(&c));
    usb_serial_jtag_vfs_use_driver();
    printf("LISTEN wants %d\n", bytes);
    uint32_t sum = 0;
    for (int n = 0; n < bytes;) {
        int part = bytes - n < 4096 ? bytes - n : 4096;
        for (int end = n + part; n < end;) {
            int got = usb_serial_jtag_read_bytes(to + n, end - n, pdMS_TO_TICKS(30000));
            if (got <= 0) { printf("E %d of %d came\n", n, bytes); return false; }
            for (int i = 0; i < got; i++) sum = sum * 31 + to[n + i];
            n += got;
        }
        usb_serial_jtag_write_bytes("+\n", 2, portMAX_DELAY);
    }
    printf("\nLISTEN sum %08lx\n", (unsigned long)sum);
    s_sounds = (const int16_t *)to;
    return true;
}
static int asked(void)
{
    uint8_t c;
    return usb_serial_jtag_read_bytes(&c, 1, 0) == 1 ? c : -1;
}
#endif

// What its own microphone hears of each, in thirds of an octave from 100 Hz to
// 16 kHz: 5 s of the same sound each time, in dB of its full scale.
#define N 2048
#define THIRDS 23
static void measure(void)
{
    static float re[N], im[N];
    static int16_t in[960];
    for (int piece = 0; piece < PIECES; piece++) for (int way = FIRST; way < WAYS; way++) {
        s_piece = piece; s_way = way; s_again = true;
        glass_show(way, piece, s_down_db);
        while (s_again) vTaskDelay(1);
        size_t got;
        for (int i = 0; i < 30; i++) i2s_channel_read(s_rx, in, sizeof in, &got, 100);
        double sum[THIRDS] = {0};
        int turns = 5 * 48000 / N;
        for (int t = 0; t < turns; t++) {
            for (int n = 0; n < N;) {
                int want = N - n < 480 ? N - n : 480;
                i2s_channel_read(s_rx, in, want * 4, &got, 100);
                for (int i = 0; i < want; i++, n++) {
                    re[n] = in[2 * i] / 32768.0f * (0.5f - 0.5f * cosf(6.2831853f * n / N));
                    im[n] = 0;
                }
            }
            for (int i = 1, j = 0; i < N; i++) {
                int b = N >> 1;
                for (; j & b; b >>= 1) j ^= b;
                j ^= b;
                if (i < j) { float x = re[i]; re[i] = re[j]; re[j] = x; }
            }
            for (int len = 2; len <= N; len <<= 1) for (int k = 0; k < len / 2; k++) {
                float c = cosf(6.2831853f * k / len), s = -sinf(6.2831853f * k / len);
                for (int i = k; i < N; i += len) {
                    int j = i + len / 2;
                    float x = re[j] * c - im[j] * s, y = re[j] * s + im[j] * c;
                    re[j] = re[i] - x; im[j] = im[i] - y;
                    re[i] += x; im[i] += y;
                }
            }
            for (int k = 1; k < N / 2; k++) {
                int b = lrintf(3 * log2f(k * 48000.0f / N / 100));
                if (b >= 0 && b < THIRDS) sum[b] += re[k] * re[k] + im[k] * im[k];
            }
        }
        printf("M %d %d", piece, way);
        for (int b = 0; b < THIRDS; b++) printf(" %.1f", 10 * log10(sum[b] / turns * 16 / 3 / N / N + 1e-12));
        printf("\n");
    }
    printf("LISTEN measured\n");
}

static uint8_t expander(uint8_t reg)
{
    uint8_t v = 0xFF;
    i2c_master_transmit_receive(s_exp, &reg, 1, &v, 1, 20);
    return v;
}

void app_main(void)
{
    vTaskDelay(1000);
    i2c_master_bus_config_t b = {.i2c_port = 0, .sda_io_num = 4, .scl_io_num = 5,
                                 .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_master_bus_handle_t bus;
    ESP_ERROR_CHECK(i2c_new_master_bus(&b, &bus));
    i2c_device_config_t d = {.device_address = 0x18, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_codec));
    d.device_address = 0x20;
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_exp));
    gpio_reset_pin(TOP);
    gpio_set_direction(TOP, GPIO_MODE_INPUT);
    // The screen's supply, P7 of the expander: high, and then an output. Then its reset.
    gpio_reset_pin(GLASS_RESET);
    gpio_set_level(GLASS_RESET, 1);
    gpio_set_direction(GLASS_RESET, GPIO_MODE_OUTPUT);
    ESP_ERROR_CHECK(i2c_master_transmit(s_exp, (uint8_t[]){1, expander(1) | 0x80}, 2, 20));
    ESP_ERROR_CHECK(i2c_master_transmit(s_exp, (uint8_t[]){3, expander(3) & 0x7F}, 2, 20));
    vTaskDelay(20);
    gpio_set_level(GLASS_RESET, 0);
    vTaskDelay(10);
    gpio_set_level(GLASS_RESET, 1);
    vTaskDelay(130);
    glass_up();

    int bytes = 0;
    for (int i = 0; i < PIECES; i++) bytes += 2 * LONG[i];
    if (!load(bytes)) return;
    codec();
    i2s_up();
    esp_event_loop_create_default();
    int a = esp_hosted_init(), c = esp_hosted_connect_to_slave();
    esp_hosted_cp_gpio_config_t g = {.pin_bit_mask = 1ull << AMP, .mode = 3};
    int e = esp_hosted_cp_gpio_config(&g), on = esp_hosted_cp_gpio_set_level(AMP, 1);
    printf("LISTEN amplifier %d %d %d %d, heap %d\n", a, c, e, on, (int)heap_caps_get_free_size(MALLOC_CAP_INTERNAL));
    vTaskDelay(200);
    glass_show(s_way, 0, s_down_db);
    xTaskCreatePinnedToCore(play, "play", 4096, NULL, 20, NULL, 1);

    // The top button and, of the pad, the right, the up and the down. Not the left.
    uint8_t was = 0xFF;
    for (;;) {
        vTaskDelay(15);
        if (asked() == 'm') {
            int was_db = s_down_db;
            s_down_db = 0;
            measure();
            s_down_db = was_db;
            glass_show(s_way, s_piece, s_down_db);
        }
        uint8_t now = (expander(0) & 0x7F) | gpio_get_level(TOP) << 7, went = was & ~now;
        was = now;
        if (went & 0x80) s_way = s_way + 1 < WAYS ? s_way + 1 : FIRST;
        if (went & 1 << 4) s_piece = (s_piece + 1) % PIECES;
        if (went & 1 << 1 && s_down_db > 0) s_down_db -= 3;
        if (went & 1 << 3 && s_down_db < 18) s_down_db += 3;
        if (went & 0x9A) glass_show(s_way, s_piece, s_down_db);
    }
}
