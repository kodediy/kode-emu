// The Kode Dot's sound, measured on a real one: what its own microphone hears of
// its speaker, while a computer beside it records the same. It waits for a 'g'.
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "driver/i2s_std.h"
#include "esp_event.h"
#include "esp_heap_caps.h"
#include "esp_hosted.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define AMP 4 // the C5's pin that turns the amplifier on
#define TAU 6.283185307f

static i2c_master_dev_handle_t s_dev;
static i2s_chan_handle_t s_tx, s_rx;
static bool s_c5;

static void w(uint8_t reg, uint8_t val)
{
    uint8_t b[] = {reg, val};
    esp_err_t e = i2c_master_transmit(s_dev, b, 2, 100);
    if (e) printf("E codec %02x %s\n", reg, esp_err_to_name(e));
}
static void words(uint8_t reg, uint32_t v)
{
    for (int i = 0; i < 4; i++) w(reg + i, v >> (24 - 8 * i));
}
// B0, B1, A1 at 48 kHz: a low-pass of the first order at 1 kHz.
static const uint32_t LOW[] = {0x09afbfef, 0x09afbfef, 0x0134bfef};
// B0, A1, A2, B1, B2: 12 dB less at 2 kHz, Q 1.
static const uint32_t CUT[] = {0x013aa56d, 0x0012a1ad, 0x234aa18f, 0x211ae3bd, 0x022ba9ef};

static void codec(int osr, int gain)
{
    // As esp_codec_dev leaves it, with MCLK of 256 a frame; both volumes at 0 dB.
    const uint8_t set[][2] = {{0x00, 0x1F}, {0x00, 0x00}, {0x00, 0x80}, {0x01, 0x3F}, {0x02, 0x00}, {0x03, 0x10}, {0x04, osr},
        {0x05, 0x00}, {0x06, 0x03}, {0x07, 0x00}, {0x08, 0xFF}, {0x09, 0x0C}, {0x0A, 0x0C}, {0x0B, 0x00}, {0x0C, 0x00},
        {0x10, 0x1F}, {0x11, 0x7F}, {0x0D, 0x01}, {0x0E, 0x02}, {0x12, 0x00}, {0x13, 0x10}, {0x14, 0x10 | gain}, {0x15, 0x00},
        {0x16, 0x00}, {0x17, 0xBF}, {0x18, 0x00}, {0x1B, 0x0A}, {0x1C, 0x6A}, {0x31, 0x00}, {0x32, 0xBF}, {0x34, 0x00},
        {0x37, 0x08}, {0x44, 0x08}, {0x45, 0x00}};
    for (int i = 0; i < sizeof set / 2; i++) w(set[i][0], set[i][1]);
}

static void down(void)
{
    if (!s_tx) return;
    i2s_del_channel(s_tx); i2s_del_channel(s_rx);
    gpio_reset_pin(36);
    s_tx = NULL;
}
static void up(int rate, bool msb, bool mclk)
{
    down();
    i2s_chan_config_t c = I2S_CHANNEL_DEFAULT_CONFIG(0, I2S_ROLE_MASTER);
    c.auto_clear = true; c.dma_desc_num = 8; c.dma_frame_num = 240;
    ESP_ERROR_CHECK(i2s_new_channel(&c, &s_tx, &s_rx));
    i2s_std_config_t s = {
        .clk_cfg = I2S_STD_CLK_DEFAULT_CONFIG(rate),
        .slot_cfg = I2S_STD_PHILIPS_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO),
        .gpio_cfg = {.mclk = mclk ? 36 : I2S_GPIO_UNUSED, .bclk = 34, .ws = 37, .dout = 38, .din = 33},
    };
    if (msb) s.slot_cfg = (i2s_std_slot_config_t)I2S_STD_MSB_SLOT_DEFAULT_CONFIG(I2S_DATA_BIT_WIDTH_16BIT, I2S_SLOT_MODE_STEREO);
    ESP_ERROR_CHECK(i2s_channel_init_std_mode(s_tx, &s));
    ESP_ERROR_CHECK(i2s_channel_init_std_mode(s_rx, &s));
}

// A segment: a chirp to find it by (0.3 s, 500 to 3000 Hz, and 0.2 s of nothing)
// and its tones, each TONE seconds and GAP of nothing. A 0 is a silence as long.
#define LEAD 0.5f
#define TONE 0.25f
#define GAP 0.05f
static const float *s_f;
static int s_n, s_rate;
static float s_amp;
static float *s_env; // of the turns: 2 kHz, one a millisecond
static int64_t s_t0;

static int16_t sample(int n)
{
    int lead = LEAD * s_rate, every = (TONE + GAP) * s_rate, tone = TONE * s_rate, edge = 0.005f * s_rate;
    float v = 0;
    if (n < lead) {
        float t = (float)n / s_rate;
        if (t < 0.3f) v = 0.3f * sinf(TAU * fmodf(500 * t + 2500 / 0.6f * t * t, 1));
    } else {
        int k = (n - lead) / every, at = (n - lead) % every;
        if (k < s_n && at < tone && s_f[k] > 0) {
            float ramp = at < edge ? (float)at / edge : at > tone - edge ? (float)(tone - at) / edge : 1;
            // In whole and part, or a float runs out of digits.
            v = s_amp * ramp * sinf(TAU * fmodf((float)((int64_t)(s_f[k] * 100 + 0.5f) * at % ((int64_t)s_rate * 100)) / ((int64_t)s_rate * 100), 1));
        }
    }
    return (int16_t)lrintf(32767 * v);
}

static int16_t s_out[480], s_in[480];

static void begin(int *sent)
{
    *sent = 0;
    size_t moved;
    for (;;) {
        for (int i = 0; i < 240; i++) s_out[2 * i] = s_out[2 * i + 1] = sample(*sent + i);
        moved = 0;
        if (i2s_channel_preload_data(s_tx, s_out, sizeof s_out, &moved) || moved < sizeof s_out) break;
        *sent += 240;
    }
    *sent += moved / 4;
    ESP_ERROR_CHECK(i2s_channel_enable(s_rx));
    ESP_ERROR_CHECK(i2s_channel_enable(s_tx));
    s_t0 = esp_timer_get_time();
}

static void segment(const char *what, const float *f, int n, float amp, int rate)
{
    s_f = f; s_n = n; s_amp = amp; s_rate = rate;
    printf("S %s rate %d amp %.3f tones %d\n", what, rate, amp, n);
    int sent, lead = LEAD * rate, every = (TONE + GAP) * rate;
    begin(&sent);
    int from = 0.08f * rate, to = 0.24f * rate;
    double c = 0, s = 0, all = 0, sum = 0; int peak = 0, count = 0;
    static float got[64][5];
    for (int n0 = 0; n0 < lead + n * every; n0 += 240) {
        size_t moved = 0;
        if (i2s_channel_read(s_rx, s_in, sizeof s_in, &moved, 200)) { printf("E read\n"); break; }
        for (int i = 0; i < 240; i++) {
            int m = n0 + i - lead;
            if (m < 0) continue;
            int k = m / every, at = m % every;
            if (k >= n || at < from || at >= to) continue;
            float x = s_in[2 * i] / 32768.0f;
            float p = TAU * (float)((int64_t)(f[k] * 100 + 0.5f) * at % ((int64_t)rate * 100)) / ((int64_t)rate * 100);
            // A Hann window: neither a whole number of waves nor the room matter.
            float h = 0.5f - 0.5f * cosf(TAU * (at - from) / (to - from));
            c += h * x * cosf(p); s += h * x * sinf(p); all += x * x; sum += x; count++;
            if (abs(s_in[2 * i]) > peak) peak = abs(s_in[2 * i]);
            if (at == to - 1) {
                float mean = sum / count;
                got[k][0] = 20 * log10f(4 * sqrt(c * c + s * s) / count + 1e-9f);
                got[k][1] = 10 * log10f(2 * (all / count - mean * mean) + 1e-12f);
                got[k][2] = 20 * log10f(peak / 32768.0f + 1e-9f);
                got[k][3] = atan2f(c, s) * 360 / TAU; got[k][4] = mean;
                c = s = all = sum = 0; peak = count = 0;
            }
        }
        for (int i = 0; i < 240; i++) s_out[2 * i] = s_out[2 * i + 1] = sample(sent + i);
        sent += 240;
        if (i2s_channel_write(s_tx, s_out, sizeof s_out, &moved, 200)) printf("E write\n");
    }
    i2s_channel_disable(s_tx); i2s_channel_disable(s_rx);
    for (int k = 0; k < n; k++)
        printf("T %.1f %.2f %.2f %.2f %.1f\n", f[k], got[k][0], got[k][1], got[k][2], got[k][3]);
}

// The amplifier's turns: what the C5 is told and when.
#define TURNS 5
static int64_t s_said[2 * TURNS][2];
static volatile bool s_turned;
static void turns(void *arg)
{
    vTaskDelay(500);
    for (int i = 0; i < 2 * TURNS; i++) {
        s_said[i][0] = esp_timer_get_time();
        esp_err_t e = esp_hosted_cp_gpio_set_level(AMP, i & 1);
        s_said[i][1] = esp_timer_get_time();
        if (e) printf("E amp %s\n", esp_err_to_name(e));
        vTaskDelay(i & 1 ? 500 : 350 + 97 * (i / 2));
    }
    s_turned = true;
    vTaskDelete(NULL);
}
static void amplifier(void)
{
    static const float two[] = {2000};
    s_f = two; s_n = 0; s_amp = 0; s_rate = 48000;
    static int16_t wave[24];
    for (int i = 0; i < 24; i++) wave[i] = lrintf(32767 * 0.3f * sinf(TAU * i / 24));
    int sent;
    begin(&sent);
    s_turned = false;
    xTaskCreatePinnedToCore(turns, "turns", 4096, NULL, 5, NULL, 1);
    int ms = 0; int64_t late = INT64_MAX;
    for (int n0 = 0; !s_turned && ms < 7995; n0 += 240) {
        size_t moved = 0;
        i2s_channel_read(s_rx, s_in, sizeof s_in, &moved, 200);
        int64_t t = esp_timer_get_time() - (int64_t)(n0 + 240) * 125 / 6;
        if (t < late) late = t; // when sample 0 was, seen from here
        for (int j = 0; j < 5; j++, ms++) {
            float c = 0, s = 0;
            for (int i = 0; i < 48; i++) {
                float x = s_in[2 * (j * 48 + i)] / 32768.0f;
                c += x * cosf(TAU * i / 24); s += x * sinf(TAU * i / 24);
            }
            s_env[ms] = sqrtf(c * c + s * s) / 24;
        }
        for (int i = 0; i < 240; i++) s_out[2 * i] = s_out[2 * i + 1] = wave[(sent + i) % 24];
        sent += 240;
        i2s_channel_write(s_tx, s_out, sizeof s_out, &moved, 200);
    }
    i2s_channel_disable(s_tx); i2s_channel_disable(s_rx);
    printf("A ms %d enable %lld first %lld\n", ms, s_t0, late);
    for (int i = 0; i < 2 * TURNS; i++) printf("G %d %.2f %.2f\n", i & 1, (s_said[i][0] - late) / 1000.0, (s_said[i][1] - late) / 1000.0);
    for (int i = 0; i < ms; i += 20) {
        printf("V %d", i);
        for (int j = i; j < i + 20 && j < ms; j++) printf(" %d", (int)(s_env[j] * 1e5f));
        printf("\n");
    }
}

static void all(void)
{
    static float f[48];
    for (int i = 0; i < 45; i++) f[i] = 100 * powf(2, i / 6.0f); // to 16 127 Hz
#ifdef AUTO
    const int F = 7; // an emulator is not in a hurry, who waits for it is
    for (int i = 0; i < F; i++) f[i] = 100 * powf(2, i);
#else
    const int F = 45;
#endif
    static const float few[] = {300, 500, 700, 1000, 1400, 2000, 2800, 4000, 5000, 6500, 7500}, none[] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0};
    if (s_c5) esp_hosted_cp_gpio_set_level(AMP, 1);
    vTaskDelay(300);
    codec(0x10, 0x0A); up(48000, false, true);
    segment("room", none, 10, 0, 48000);
    segment("low", f, F, 0.1f, 48000);
    codec(0x10, 0x00);
    segment("full", f, F, 1.0f, 48000);
    segment("full", f, F, 1.0f, 48000);
    codec(0x10, 0x0A);
    segment("low", f, F, 0.1f, 48000);
    codec(0x10, 0x04); // 12 dB in the microphone from here on
    segment("base", few, 11, 0.3f, 48000);
    for (int i = 0; i < 3; i++) words(0x38 + 4 * i, LOW[i]);
    w(0x37, 0x00); segment("dac-eq", few, 11, 0.3f, 48000); w(0x37, 0x08);
    for (int i = 0; i < 5; i++) words(0x1D + 4 * i, CUT[i]);
    w(0x1C, 0x2A); segment("adc-eq", few, 11, 0.3f, 48000); w(0x1C, 0x6A);
    static const int rates[] = {44100, 32000, 24000, 22050, 16000, 8000};
    for (int i = 0; i < 6; i++) {
        codec(rates[i] <= 16000 ? 0x20 : 0x10, 0x04);
        up(rates[i], false, true);
        segment("rate", few, 11, 0.3f, rates[i]);
    }
    codec(0x10, 0x04); up(16000, false, true); segment("rate-osr10", few, 11, 0.3f, 16000);
    codec(0x10, 0x04); up(48000, true, true); segment("msb", few, 11, 0.03f, 48000);
    codec(0x10, 0x04); up(48000, false, false); segment("no-mclk", few, 11, 0.1f, 48000);
    codec(0x10, 0x04); up(48000, false, true);
    segment("base", few, 11, 0.3f, 48000);
    if (s_c5) {
        amplifier();
        esp_hosted_cp_gpio_set_level(AMP, 0); vTaskDelay(200);
        segment("amp-off", few, 11, 0.3f, 48000);
    }
    down();
    codec(0x10, 0x00);
}

void app_main(void)
{
    vTaskDelay(1000);
    printf("BENCH up, heap %d\n", (int)heap_caps_get_free_size(MALLOC_CAP_INTERNAL));
    s_env = heap_caps_calloc(8000, sizeof *s_env, MALLOC_CAP_SPIRAM);
    if (!s_env) { printf("E no PSRAM\n"); return; }
    i2c_master_bus_config_t b = {.i2c_port = 0, .sda_io_num = 4, .scl_io_num = 5,
                                 .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = true};
    i2c_master_bus_handle_t bus;
    ESP_ERROR_CHECK(i2c_new_master_bus(&b, &bus));
    i2c_device_config_t d = {.device_address = 0x18, .scl_speed_hz = 400000};
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &d, &s_dev));
    printf("codec %s\n", esp_err_to_name(i2c_master_probe(bus, 0x18, 100)));
#ifndef NO_C5
    esp_event_loop_create_default();
    int a = esp_hosted_init(), c = esp_hosted_connect_to_slave(), on = -1;
    esp_hosted_cp_gpio_config_t g = {.pin_bit_mask = 1ull << AMP, .mode = 3};
    int e = esp_hosted_cp_gpio_config(&g);
    int64_t t = esp_timer_get_time();
    int q = esp_hosted_cp_gpio_get_level(AMP, &on);
    s_c5 = !a && !c && !esp_hosted_cp_gpio_set_level(AMP, 0);
    printf("c5 %d %d, config %d, level %d %d, %d us for two calls, ok %d\n", a, c, e, q, on, (int)(esp_timer_get_time() - t), s_c5);
#endif
    printf("heap %d\nBENCH ready\n", (int)heap_caps_get_free_size(MALLOC_CAP_INTERNAL));
    for (int waited = 0;; waited++) {
        int k = getchar();
#ifdef AUTO
        if (!waited) k = 'g';
#endif
        if (k == 'g') { all(); printf("BENCH done\n"); }
        vTaskDelay(20);
    }
}
