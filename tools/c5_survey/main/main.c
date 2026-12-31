/* Each of the ESP32-C5's peripherals that esp-emu's own list leaves out or in
 * doubt, tried by itself through ESP-IDF's driver, and what it does told. One
 * that crashes or hangs is told so and the next one goes on after a reset. */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "driver/ana_cmpr.h"
#include "driver/dedic_gpio.h"
#include "driver/gpio.h"
#include "driver/gpio_filter.h"
#include "driver/gptimer.h"
#include "driver/ledc.h"
#include "driver/parlio_rx.h"
#include "driver/parlio_tx.h"
#include "driver/pulse_cnt.h"
#include "driver/rmt_encoder.h"
#include "driver/rmt_tx.h"
#include "driver/rtc_io.h"
#include "driver/sdm.h"
#include "driver/temperature_sensor.h"
#include "driver/uart.h"
#include "esp_adc/adc_oneshot.h"
#include "esp_async_memcpy.h"
#include "esp_attr.h"
#include "esp_cpu.h"
#include "esp_heap_caps.h"
#include "esp_random.h"
#include "esp_system.h"
#include "esp_timer.h"
#include "esp_twai.h"
#include "esp_twai_onchip.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "hal/pmu_ll.h"
#include "lp_core_i2c.h"
#include "lp_core_uart.h"
#include "ulp_lp_core.h"
#include "lp_main.h"

#define TRY(x) do { esp_err_t e_ = (x); if (e_ != ESP_OK) { printf("%s: %s; ", #x, esp_err_to_name(e_)); return false; } } while (0)

extern const uint8_t lp_start[] asm("_binary_lp_main_bin_start");
extern const uint8_t lp_end[] asm("_binary_lp_main_bin_end");

/* How many times @pin rises in @ms. */
static int rises(int pin, int ms)
{
    pcnt_unit_handle_t u;
    pcnt_channel_handle_t c;
    pcnt_unit_config_t uc = {.low_limit = -1, .high_limit = 32000};
    pcnt_chan_config_t cc = {.edge_gpio_num = pin, .level_gpio_num = -1};
    int n = -1;
    if (pcnt_new_unit(&uc, &u) || pcnt_new_channel(u, &cc, &c)) {
        return n;
    }
    pcnt_channel_set_edge_action(c, PCNT_CHANNEL_EDGE_ACTION_INCREASE, PCNT_CHANNEL_EDGE_ACTION_HOLD);
    pcnt_unit_enable(u);
    pcnt_unit_clear_count(u);
    pcnt_unit_start(u);
    esp_rom_delay_us(ms * 1000);
    pcnt_unit_get_count(u, &n);
    pcnt_unit_stop(u);
    pcnt_unit_disable(u);
    pcnt_del_channel(c);
    pcnt_del_unit(u);
    return n;
}

static bool temperature(void)
{
    temperature_sensor_handle_t t;
    temperature_sensor_config_t c = TEMPERATURE_SENSOR_CONFIG_DEFAULT(-10, 80);
    float v = -999;
    TRY(temperature_sensor_install(&c, &t));
    TRY(temperature_sensor_enable(t));
    TRY(temperature_sensor_get_celsius(t, &v));
    printf("%.1f C; ", v);
    return v > 0 && v < 80;
}

static volatile int s_crossed;
static bool IRAM_ATTR crossed(ana_cmpr_handle_t c, const ana_cmpr_cross_event_data_t *e, void *ctx)
{
    s_crossed++;
    return false;
}

static bool comparator(void)
{
    ana_cmpr_handle_t c;
    ana_cmpr_config_t cc = {.unit = 0, .clk_src = ANA_CMPR_CLK_SRC_DEFAULT, .ref_src = ANA_CMPR_REF_SRC_INTERNAL, .cross_type = ANA_CMPR_CROSS_ANY};
    TRY(ana_cmpr_new_unit(&cc, &c));
    ana_cmpr_internal_ref_config_t r = {.ref_volt = ANA_CMPR_REF_VOLT_50_PCT_VDD};
    TRY(ana_cmpr_set_internal_reference(c, &r));
    ana_cmpr_event_callbacks_t cb = {.on_cross = crossed};
    TRY(ana_cmpr_register_event_callbacks(c, &cb, NULL));
    TRY(ana_cmpr_enable(c));
    int src;
    TRY(ana_cmpr_get_gpio(0, ANA_CMPR_SOURCE_CHAN, &src));
    for (int i = 0; i < 6; i++) {
        gpio_set_pull_mode(src, i & 1 ? GPIO_PULLDOWN_ONLY : GPIO_PULLUP_ONLY);
        vTaskDelay(2);
    }
    printf("IO%d, %d crossings; ", src, s_crossed);
    return s_crossed > 3;
}

static volatile size_t s_got;
static bool IRAM_ATTR received(parlio_rx_unit_handle_t u, const parlio_rx_event_data_t *e, void *ctx)
{
    s_got = e->recv_bytes;
    return false;
}

static bool parlio(void)
{
    parlio_tx_unit_handle_t tx;
    parlio_tx_unit_config_t tc = {.clk_src = PARLIO_CLK_SRC_DEFAULT, .data_width = 4, .clk_in_gpio_num = -1, .output_clk_freq_hz = 1000000,
        .data_gpio_nums = {0, 1, 2, 3}, .clk_out_gpio_num = 7, .valid_gpio_num = 8, .trans_queue_depth = 4, .max_transfer_size = 256,
        .sample_edge = PARLIO_SAMPLE_EDGE_NEG};
    TRY(parlio_new_tx_unit(&tc, &tx));
    TRY(parlio_tx_unit_enable(tx));
    static DMA_ATTR uint8_t out[64], in[64];
    for (int i = 0; i < 64; i++) {
        out[i] = i * 7 + 1;
    }
    parlio_rx_unit_handle_t rx;
    parlio_rx_unit_config_t rc = {.trans_queue_depth = 4, .max_recv_size = 256, .data_width = 4, .clk_src = PARLIO_CLK_SRC_EXTERNAL,
        .ext_clk_freq_hz = 1000000, .clk_in_gpio_num = 7, .clk_out_gpio_num = -1, .valid_gpio_num = 8, .data_gpio_nums = {0, 1, 2, 3}};
    TRY(parlio_new_rx_unit(&rc, &rx));
    parlio_rx_delimiter_handle_t d;
    parlio_rx_level_delimiter_config_t dc = {.valid_sig_line_id = PARLIO_RX_UNIT_MAX_DATA_WIDTH - 1, .sample_edge = PARLIO_SAMPLE_EDGE_POS,
        .bit_pack_order = PARLIO_BIT_PACK_ORDER_LSB, .eof_data_len = 64};
    TRY(parlio_new_rx_level_delimiter(&dc, &d));
    parlio_rx_event_callbacks_t cb = {.on_receive_done = received};
    TRY(parlio_rx_unit_register_event_callbacks(rx, &cb, NULL));
    TRY(parlio_rx_unit_enable(rx, true));
    parlio_receive_config_t r = {.delimiter = d};
    TRY(parlio_rx_unit_receive(rx, in, 64, &r));
    parlio_transmit_config_t t = {.idle_value = 0};
    TRY(parlio_tx_unit_transmit(tx, out, 64 * 8, &t));
    TRY(parlio_tx_unit_wait_all_done(tx, 500));
    vTaskDelay(10);
    printf("sent, %d back; ", (int)s_got);
    return s_got == 64 && !memcmp(in, out, 64);
}

static bool sigma_delta(void)
{
    sdm_channel_handle_t s;
    sdm_config_t c = {.clk_src = SDM_CLK_SRC_DEFAULT, .sample_rate_hz = 1000000, .gpio_num = 0};
    TRY(sdm_new_channel(&c, &s));
    TRY(sdm_channel_enable(s));
    TRY(sdm_channel_set_pulse_density(s, 0));
    gpio_input_enable(0);
    int n = rises(0, 10);
    printf("%d rises in 10 ms at half density; ", n);
    return n > 1000;
}

static bool dedicated(void)
{
    dedic_gpio_bundle_handle_t o, i;
    const int pins[] = {0, 1, 2, 3};
    gpio_config_t g = {.pin_bit_mask = 0xF, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    dedic_gpio_bundle_config_t oc = {.gpio_array = pins, .array_size = 4, .flags = {.out_en = 1}};
    dedic_gpio_bundle_config_t ic = {.gpio_array = pins, .array_size = 4, .flags = {.in_en = 1}};
    TRY(dedic_gpio_new_bundle(&oc, &o));
    TRY(dedic_gpio_new_bundle(&ic, &i));
    dedic_gpio_bundle_write(o, 0xF, 0xA);
    esp_rom_delay_us(5);
    for (int p = 0; p < 4; p++) {
        gpio_input_enable(p);
    }
    uint32_t v = dedic_gpio_bundle_read_in(i), pads = 0;
    for (int p = 0; p < 4; p++) {
        pads |= gpio_get_level(p) << p;
    }
    printf("wrote 0xa, the pads are 0x%" PRIx32 ", read 0x%" PRIx32 "; ", pads, v);
    /* And the way in by itself, of pads driven the usual way. */
    dedic_gpio_del_bundle(o);
    for (int p = 0; p < 4; p++) {
        gpio_set_direction(p, GPIO_MODE_INPUT_OUTPUT);
        gpio_set_level(p, p & 1);
    }
    printf("driven as 0xa, read 0x%" PRIx32 "; ", dedic_gpio_bundle_read_in(i));
    return v == 0xA;
}

/* A 1 us pulse must not pass a 10 us... window of the filter; a long one must. */
static bool glitch(void)
{
    gpio_glitch_filter_handle_t f;
    gpio_config_t g = {.pin_bit_mask = 1, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    ledc_timer_config_t t = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_5_BIT, .timer_num = 0, .freq_hz = 1000000, .clk_cfg = LEDC_AUTO_CLK};
    TRY(ledc_timer_config(&t));
    ledc_channel_config_t c = {.gpio_num = 0, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = 4};
    TRY(ledc_channel_config(&c));
    gpio_input_enable(0);
    int without = rises(0, 5);
    gpio_flex_glitch_filter_config_t fc = {.clk_src = GLITCH_FILTER_CLK_SRC_DEFAULT, .gpio_num = 0, .window_width_ns = 500, .window_thres_ns = 400};
    TRY(gpio_new_flex_glitch_filter(&fc, &f));
    TRY(gpio_glitch_filter_enable(f));
    int with = rises(0, 5);
    printf("125 ns pulses: %d without it, %d with it; ", without, with);
    return without > 1000 && with < 10;
}

static bool lp_core(void)
{
    TRY(ulp_lp_core_load_binary(lp_start, lp_end - lp_start));
    ulp_lp_core_cfg_t c = {.wakeup_source = ULP_LP_CORE_WAKEUP_SOURCE_LP_TIMER, .lp_timer_sleep_duration_us = 10000};
    TRY(ulp_lp_core_run(&c));
    vTaskDelay(pdMS_TO_TICKS(200));
    printf("%" PRIu32 " beats in 200 ms at 10 ms; ", ulp_beats);
    return ulp_beats > 10;
}

static bool lp_uart(void)
{
    lp_core_uart_cfg_t c = LP_CORE_UART_DEFAULT_CONFIG();
    TRY(lp_core_uart_init(&c));
    return true;
}

static bool lp_i2c(void)
{
    lp_core_i2c_cfg_t c = LP_CORE_I2C_DEFAULT_CONFIG();
    TRY(lp_core_i2c_master_init(LP_I2C_NUM_0, &c));
    return true;
}

static volatile int s_can;
static bool IRAM_ATTR can_in(twai_node_handle_t h, const twai_rx_done_event_data_t *e, void *ctx)
{
    static uint8_t b[64];
    twai_frame_t f = {.buffer = b, .buffer_len = 64};
    if (twai_node_receive_from_isr(h, &f) == ESP_OK) {
        s_can = b[0];
    }
    return false;
}

static bool can(void)
{
    twai_node_handle_t n;
    twai_onchip_node_config_t c = {.io_cfg = {.tx = 0, .rx = 0, .quanta_clk_out = -1, .bus_off_indicator = -1}, .bit_timing = {.bitrate = 500000},
        .data_timing = {.bitrate = 2000000}, .tx_queue_depth = 2, .flags = {.enable_self_test = 1, .enable_loopback = 1}};
    TRY(twai_new_node_onchip(&c, &n));
    twai_event_callbacks_t cb = {.on_rx_done = can_in};
    TRY(twai_node_register_event_callbacks(n, &cb, NULL));
    TRY(twai_node_enable(n));
    static uint8_t d[64] = {0x5A};
    twai_frame_t f = {.header = {.id = 1, .fdf = 1, .brs = 1}, .buffer = d, .buffer_len = 64};
    TRY(twai_node_transmit(n, &f, 100));
    vTaskDelay(5);
    printf("FD frame came back 0x%x; ", s_can);
    return s_can == 0x5A;
}

static bool adc(void)
{
    adc_oneshot_unit_handle_t a;
    adc_oneshot_unit_init_cfg_t c = {.unit_id = ADC_UNIT_1};
    TRY(adc_oneshot_new_unit(&c, &a));
    adc_oneshot_chan_cfg_t cc = {.atten = ADC_ATTEN_DB_12, .bitwidth = ADC_BITWIDTH_DEFAULT};
    TRY(adc_oneshot_config_channel(a, ADC_CHANNEL_0, &cc));
    int hi, lo;
    gpio_set_pull_mode(1, GPIO_PULLUP_ONLY);
    TRY(adc_oneshot_read(a, ADC_CHANNEL_0, &hi));
    gpio_set_pull_mode(1, GPIO_PULLDOWN_ONLY);
    TRY(adc_oneshot_read(a, ADC_CHANNEL_0, &lo));
    printf("pulled up %d, down %d; ", hi, lo);
    return hi > 3000 && lo < 100;
}

static bool carrier(void)
{
    rmt_channel_handle_t ch;
    rmt_tx_channel_config_t c = {.gpio_num = 0, .clk_src = RMT_CLK_SRC_DEFAULT, .resolution_hz = 1000000, .mem_block_symbols = 48, .trans_queue_depth = 1};
    TRY(rmt_new_tx_channel(&c, &ch));
    rmt_carrier_config_t cc = {.frequency_hz = 38000, .duty_cycle = 0.33};
    TRY(rmt_apply_carrier(ch, &cc));
    TRY(rmt_enable(ch));
    gpio_input_enable(0);
    rmt_encoder_handle_t e;
    rmt_copy_encoder_config_t ec = {};
    TRY(rmt_new_copy_encoder(&ec, &e));
    static const rmt_symbol_word_t mark = {.duration0 = 10000, .level0 = 1, .duration1 = 100, .level1 = 0};
    rmt_transmit_config_t t = {};
    TRY(rmt_transmit(ch, e, &mark, sizeof mark, &t));
    int n = rises(0, 9);
    printf("%d pulses in 9 ms of mark at 38 kHz; ", n);
    return n > 300;
}

static volatile bool s_copied;
static bool IRAM_ATTR copied(async_memcpy_handle_t h, async_memcpy_event_t *e, void *ctx)
{
    s_copied = true;
    return false;
}

static bool memory_copy(void)
{
    async_memcpy_handle_t h;
    async_memcpy_config_t c = ASYNC_MEMCPY_DEFAULT_CONFIG();
    TRY(esp_async_memcpy_install(&c, &h));
    static DMA_ATTR uint8_t a[1024], b[1024];
    memset(a, 0xA5, sizeof a);
    TRY(esp_async_memcpy(h, b, a, sizeof a, copied, NULL));
    vTaskDelay(2);
    return s_copied && !memcmp(a, b, sizeof a);
}

/* A pin held keeps its level whatever it is told, until let go. */
static bool hold(void)
{
    gpio_config_t g = {.pin_bit_mask = 1 << 2 | 1 << 8, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    bool ok = true;
    for (int i = 0; i < 2; i++) {
        int pin = i ? 8 : 2;
        gpio_set_level(pin, 1);
        gpio_hold_en(pin);
        gpio_set_level(pin, 0);
        int held = gpio_get_level(pin);
        gpio_hold_dis(pin);
        int after = gpio_get_level(pin);
        printf("IO%d held %d, let go %d; ", pin, held, after);
        ok &= held && !after;
    }
    return ok;
}

static bool low_power_pin(void)
{
    TRY(rtc_gpio_init(2));
    TRY(rtc_gpio_set_direction(2, RTC_GPIO_MODE_INPUT_OUTPUT));
    TRY(rtc_gpio_set_level(2, 1));
    int hi = rtc_gpio_get_level(2);
    printf("the pad is %d; ", gpio_get_level(2));
    TRY(rtc_gpio_set_level(2, 0));
    int lo = rtc_gpio_get_level(2);
    printf("1 reads %d, 0 reads %d; ", hi, lo);
    rtc_gpio_set_direction(2, RTC_GPIO_MODE_INPUT_ONLY);
    rtc_gpio_pullup_en(2);
    esp_rom_delay_us(10);
    printf("pulled up reads %d; ", (int)rtc_gpio_get_level(2));
    return hi && !lo;
}

static bool chance(void)
{
    uint32_t a = esp_random(), b = esp_random();
    printf("%08" PRIx32 " %08" PRIx32 "; ", a, b);
    return a != b;
}

static bool uart1(void)
{
    uart_config_t c = {.baud_rate = 115200, .data_bits = UART_DATA_8_BITS, .stop_bits = UART_STOP_BITS_1, .source_clk = UART_SCLK_DEFAULT};
    TRY(uart_driver_install(1, 256, 0, 0, NULL, 0));
    TRY(uart_param_config(1, &c));
    TRY(uart_set_pin(1, 0, 0, -1, -1));
    uart_write_bytes(1, "kode", 4);
    char b[8] = {0};
    int n = uart_read_bytes(1, b, 4, pdMS_TO_TICKS(100));
    printf("%d back on the same pin; ", n);
    return n == 4 && !memcmp(b, "kode", 4);
}

static int s_dummy;
static bool watchpoint(void)
{
    /* Left without being touched: only that it can be set. */
    TRY(esp_cpu_set_watchpoint(0, &s_dummy, 4, ESP_CPU_WATCHPOINT_STORE));
    TRY(esp_cpu_clear_watchpoint(0));
    return true;
}

static const struct { const char *name; bool (*run)(void); } TRIES[] = {
    {"temperature sensor", temperature}, {"analog comparator", comparator}, {"PARLIO", parlio}, {"sigma-delta", sigma_delta},
    {"dedicated GPIO", dedicated}, {"glitch filter", glitch}, {"LP core", lp_core}, {"LP UART", lp_uart}, {"LP I2C", lp_i2c},
    {"TWAI FD", can}, {"ADC", adc}, {"RMT carrier", carrier}, {"async memcpy", memory_copy}, {"pin hold", hold},
    {"LP IO", low_power_pin}, {"random", chance}, {"UART1", uart1}, {"watchpoint", watchpoint},
};
#define MANY ((int)(sizeof TRIES / sizeof *TRIES))

static RTC_NOINIT_ATTR uint32_t s_magic, s_next;

static void hung(void *arg)
{
    printf("HANGS\n");
    esp_restart();
}

void app_main(void)
{
    if (s_magic != 0x4B0DE || esp_reset_reason() == ESP_RST_POWERON) {
        s_magic = 0x4B0DE;
        s_next = 0;
    } else if (esp_reset_reason() != ESP_RST_SW) {
        printf("CRASHED (reset %d)\n", esp_reset_reason());
    }
    esp_timer_handle_t t;
    esp_timer_create_args_t a = {.callback = hung, .name = "hung"};
    esp_timer_create(&a, &t);
    while (s_next < MANY) {
        int i = s_next++;
        printf("TRY %s: ", TRIES[i].name);
        fflush(stdout);
        esp_timer_start_once(t, 1000000);
        bool ok = TRIES[i].run();
        esp_timer_stop(t);
        printf("%s\n", ok ? "WORKS" : "NO");
        fflush(stdout);
        esp_restart();
    }
    printf("DONE\n");
}
