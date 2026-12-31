/* Each of the ESP32-P4's peripherals that esp-emu's own list leaves out or in
 * doubt, tried by itself through ESP-IDF's driver, and what it does told. One
 * that crashes or hangs is told so and the next one goes on after a reset. */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>

#include "driver/dedic_gpio.h"
#include "driver/gpio.h"
#include "driver/gpio_filter.h"
#include "driver/bitscrambler_loopback.h"
#include "driver/gptimer.h"
#include "driver/i2c_master.h"
#include "driver/i2c_slave.h"
#include "driver/i3c_master.h"
#include "driver/ledc.h"
#include "driver/mcpwm_prelude.h"
#include "driver/pulse_cnt.h"
#include "driver/rmt_encoder.h"
#include "driver/rmt_tx.h"
#include "driver/sdm.h"
#include "driver/spi_master.h"
#include "driver/spi_slave.h"
#include "driver/temperature_sensor.h"
#include "driver/uart.h"
#include "driver/uhci.h"
#include "esp_adc/adc_continuous.h"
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
#include "esp_rom_gpio.h"
#include "soc/gpio_sig_map.h"
#include "soc/soc_caps.h"

/* Pads that the Kode Dot takes to its header J3, and one that is not of the LP side. */
enum { A = 8, B = 9, C = 10, D = 11, E = 20 };

#define TRY(x) do { esp_err_t e_ = (x); if (e_ != ESP_OK) { printf("%s: %s; ", #x, esp_err_to_name(e_)); return false; } } while (0)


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

static bool sigma_delta(void)
{
    sdm_channel_handle_t s;
    sdm_config_t c = {.clk_src = SDM_CLK_SRC_DEFAULT, .sample_rate_hz = 1000000, .gpio_num = A};
    TRY(sdm_new_channel(&c, &s));
    TRY(sdm_channel_enable(s));
    TRY(sdm_channel_set_pulse_density(s, 0));
    gpio_input_enable(A);
    int n = rises(A, 10);
    printf("%d rises in 10 ms at half density; ", n);
    return n > 1000;
}

static bool dedicated(void)
{
    dedic_gpio_bundle_handle_t o, i;
    const int pins[] = {A, B, C, D};
    gpio_config_t g = {.pin_bit_mask = 0xF << A, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    dedic_gpio_bundle_config_t oc = {.gpio_array = pins, .array_size = 4, .flags = {.out_en = 1}};
    dedic_gpio_bundle_config_t ic = {.gpio_array = pins, .array_size = 4, .flags = {.in_en = 1}};
    TRY(dedic_gpio_new_bundle(&oc, &o));
    TRY(dedic_gpio_new_bundle(&ic, &i));
    dedic_gpio_bundle_write(o, 0xF, 0xA);
    esp_rom_delay_us(5);
    for (int p = 0; p < 4; p++) {
        gpio_input_enable(A + p);
    }
    uint32_t v = dedic_gpio_bundle_read_in(i), pads = 0;
    for (int p = 0; p < 4; p++) {
        pads |= gpio_get_level(A + p) << p;
    }
    printf("wrote 0xa, the pads are 0x%" PRIx32 ", read 0x%" PRIx32 "; ", pads, v);
    /* And the way in by itself, of pads driven the usual way. */
    dedic_gpio_del_bundle(o);
    for (int p = 0; p < 4; p++) {
        gpio_set_direction(A + p, GPIO_MODE_INPUT_OUTPUT);
        gpio_set_level(A + p, p & 1);
    }
    printf("driven as 0xa, read 0x%" PRIx32 "; ", dedic_gpio_bundle_read_in(i));
    return v == 0xA;
}

/* A 1 us pulse must not pass a 10 us... window of the filter; a long one must. */
static bool glitch(void)
{
    gpio_glitch_filter_handle_t f;
    gpio_config_t g = {.pin_bit_mask = 1 << A, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    ledc_timer_config_t t = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_5_BIT, .timer_num = 0, .freq_hz = 1000000, .clk_cfg = LEDC_AUTO_CLK};
    TRY(ledc_timer_config(&t));
    ledc_channel_config_t c = {.gpio_num = A, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = 4};
    TRY(ledc_channel_config(&c));
    gpio_input_enable(A);
    int without = rises(A, 5);
    gpio_flex_glitch_filter_config_t fc = {.clk_src = GLITCH_FILTER_CLK_SRC_DEFAULT, .gpio_num = A, .window_width_ns = 500, .window_thres_ns = 400};
    TRY(gpio_new_flex_glitch_filter(&fc, &f));
    TRY(gpio_glitch_filter_enable(f));
    int with = rises(A, 5);
    printf("125 ns pulses: %d without it, %d with it; ", without, with);
    return without > 1000 && with < 10;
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
    twai_onchip_node_config_t c = {.io_cfg = {.tx = A, .rx = A, .quanta_clk_out = -1, .bus_off_indicator = -1}, .bit_timing = {.bitrate = 500000},
        .tx_queue_depth = 2, .flags = {.enable_self_test = 1, .enable_loopback = 1}};
    TRY(twai_new_node_onchip(&c, &n));
    twai_event_callbacks_t cb = {.on_rx_done = can_in};
    TRY(twai_node_register_event_callbacks(n, &cb, NULL));
    TRY(twai_node_enable(n));
    static uint8_t d[64] = {0x5A};
    twai_frame_t f = {.header = {.id = 1, .dlc = 8}, .buffer = d, .buffer_len = 8};
    TRY(twai_node_transmit(n, &f, 100));
    vTaskDelay(5);
    printf("a frame came back 0x%x; ", s_can);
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
    gpio_set_pull_mode(16, GPIO_PULLUP_ONLY);
    TRY(adc_oneshot_read(a, ADC_CHANNEL_0, &hi));
    gpio_set_pull_mode(16, GPIO_PULLDOWN_ONLY);
    TRY(adc_oneshot_read(a, ADC_CHANNEL_0, &lo));
    printf("pulled up %d, down %d; ", hi, lo);
    return hi > 3000 && lo < 100;
}

static bool carrier(void)
{
    rmt_channel_handle_t ch;
    rmt_tx_channel_config_t c = {.gpio_num = A, .clk_src = RMT_CLK_SRC_DEFAULT, .resolution_hz = 1000000, .mem_block_symbols = 48, .trans_queue_depth = 1};
    TRY(rmt_new_tx_channel(&c, &ch));
    rmt_carrier_config_t cc = {.frequency_hz = 38000, .duty_cycle = 0.33};
    TRY(rmt_apply_carrier(ch, &cc));
    TRY(rmt_enable(ch));
    gpio_input_enable(A);
    rmt_encoder_handle_t e;
    rmt_copy_encoder_config_t ec = {};
    TRY(rmt_new_copy_encoder(&ec, &e));
    static const rmt_symbol_word_t mark = {.duration0 = 10000, .level0 = 1, .duration1 = 100, .level1 = 0};
    rmt_transmit_config_t t = {};
    TRY(rmt_transmit(ch, e, &mark, sizeof mark, &t));
    int n = rises(A, 9);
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
    gpio_config_t g = {.pin_bit_mask = 1ULL << A | 1ULL << E, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    bool ok = true;
    for (int i = 0; i < 2; i++) {
        int pin = i ? E : A;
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

/* Each of the ways to turn a signal over: in the way out and in the way in. */
static bool inversion(void)
{
    gpio_config_t g = {.pin_bit_mask = 1 << A, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    gpio_set_level(A, 0);
    esp_rom_gpio_connect_out_signal(A, SIG_GPIO_OUT_IDX, true, false);
    int out = gpio_get_level(A);
    esp_rom_gpio_connect_out_signal(A, SIG_GPIO_OUT_IDX, false, false);
    /* A UART that talks upside down to itself through the pad. */
    uart_config_t c = {.baud_rate = 115200, .data_bits = UART_DATA_8_BITS, .stop_bits = UART_STOP_BITS_1, .source_clk = UART_SCLK_DEFAULT};
    TRY(uart_driver_install(1, 256, 0, 0, NULL, 0));
    TRY(uart_param_config(1, &c));
    TRY(uart_set_pin(1, A, A, -1, -1));
    TRY(uart_set_line_inverse(1, UART_SIGNAL_TXD_INV | UART_SIGNAL_RXD_INV));
    esp_rom_delay_us(200);
    int idle = gpio_get_level(A);
    uart_flush(1);
    uart_write_bytes(1, "kode", 4);
    char b[8] = {0};
    int n = uart_read_bytes(1, b, 4, pdMS_TO_TICKS(100));
    printf("0 comes out as %d; the UART rests at %d and hears %d; ", out, idle, n);
    return out == 1 && idle == 0 && n == 4 && !memcmp(b, "kode", 4);
}

/* The fixed filter takes out what is shorter than two of its clock's cycles. */
static bool pin_filter(void)
{
    ledc_timer_config_t t = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_3_BIT, .timer_num = 0, .freq_hz = 5000000, .clk_cfg = LEDC_AUTO_CLK};
    TRY(ledc_timer_config(&t));
    ledc_channel_config_t c = {.gpio_num = A, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = 1};
    TRY(ledc_channel_config(&c));
    gpio_input_enable(A);
    int without = rises(A, 1);
    gpio_glitch_filter_handle_t f;
    gpio_pin_glitch_filter_config_t fc = {.clk_src = GLITCH_FILTER_CLK_SRC_DEFAULT, .gpio_num = A};
    TRY(gpio_new_pin_glitch_filter(&fc, &f));
    TRY(gpio_glitch_filter_enable(f));
    int with = rises(A, 1);
    printf("25 ns pulses: %d without it, %d with it; ", without, with);
    return without > 1000 && with < 10;
}

static bool adc_dma(void)
{
    adc_continuous_handle_t h;
    adc_continuous_handle_cfg_t hc = {.max_store_buf_size = 1024, .conv_frame_size = 256};
    TRY(adc_continuous_new_handle(&hc, &h));
    adc_digi_pattern_config_t p = {.atten = ADC_ATTEN_DB_12, .channel = 0, .unit = ADC_UNIT_1, .bit_width = SOC_ADC_DIGI_MAX_BITWIDTH};
    adc_continuous_config_t c = {.pattern_num = 1, .adc_pattern = &p, .sample_freq_hz = 20000, .conv_mode = ADC_CONV_SINGLE_UNIT_1};
    TRY(adc_continuous_config(h, &c));
    gpio_set_pull_mode(16, GPIO_PULLUP_ONLY);
    TRY(adc_continuous_start(h));
    static uint8_t b[256];
    uint32_t n = 0;
    TRY(adc_continuous_read(h, b, sizeof b, &n, 100));
    int v = ((adc_digi_output_data_t *)b)->type2.data;
    printf("%d bytes, the first %d; ", (int)n, v);
    return n == 256 && v > 3000;
}

BITSCRAMBLER_PROGRAM(s_transpose, "transpose");
static bool scrambler(void)
{
    static DMA_ATTR uint8_t in[8] = {1, 1, 1, 1, 1, 1, 1, 1};
    uint8_t *out = heap_caps_aligned_calloc(64, 1, 64, MALLOC_CAP_DMA);
    bitscrambler_handle_t h;
    size_t n = 0;
    TRY(bitscrambler_loopback_create(&h, SOC_BITSCRAMBLER_ATTACH_GPSPI2, 64));
    TRY(bitscrambler_load_program(h, s_transpose));
    TRY(bitscrambler_loopback_run(h, in, 8, out, 64, &n));
    printf("%d bytes, %02x %02x; ", (int)n, out[0], out[1]);
    return n == 8 && out[0] == 0xFF && out[1] == 0;
}

static volatile size_t s_heard;
static bool IRAM_ATTR uhci_heard(uhci_controller_handle_t h, const uhci_rx_event_data_t *e, void *ctx)
{
    s_heard += e->recv_size;
    return false;
}

static bool uart_dma(void)
{
    uart_config_t c = {.baud_rate = 1000000, .data_bits = UART_DATA_8_BITS, .stop_bits = UART_STOP_BITS_1, .source_clk = UART_SCLK_DEFAULT};
    TRY(uart_param_config(1, &c));
    TRY(uart_set_pin(1, A, A, -1, -1));
    uhci_controller_handle_t h;
    uhci_controller_config_t hc = {.uart_port = 1, .tx_trans_queue_depth = 2, .max_transmit_size = 256, .max_receive_internal_mem = 256, .rx_eof_flags = {.idle_eof = 1}};
    TRY(uhci_new_controller(&hc, &h));
    uhci_event_callbacks_t cb = {.on_rx_trans_event = uhci_heard};
    TRY(uhci_register_event_callbacks(h, &cb, NULL));
    uint8_t *out = heap_caps_aligned_calloc(64, 1, 128, MALLOC_CAP_DMA), *in = heap_caps_aligned_calloc(64, 1, 128, MALLOC_CAP_DMA);
    memset(out, 0x5A, 100);
    TRY(uhci_receive(h, in, 128));
    TRY(uhci_transmit(h, out, 100));
    TRY(uhci_wait_all_tx_transaction_done(h, 100));
    vTaskDelay(5);
    printf("%d of 100 bytes back, %02x; ", (int)s_heard, in[99]);
    return s_heard == 100 && in[99] == 0x5A;
}

/* A master and a slave of its own on the same four pads. */
static bool spi_slave(void)
{
    spi_bus_config_t bus = {.sclk_io_num = A, .mosi_io_num = B, .miso_io_num = C, .quadwp_io_num = -1, .quadhd_io_num = -1};
    spi_slave_interface_config_t sc = {.spics_io_num = D, .queue_size = 1};
    TRY(spi_bus_initialize(SPI2_HOST, &bus, SPI_DMA_CH_AUTO));
    spi_device_handle_t m;
    spi_device_interface_config_t mc = {.clock_speed_hz = 1000000, .spics_io_num = D, .queue_size = 1};
    TRY(spi_bus_add_device(SPI2_HOST, &mc, &m));
    TRY(spi_slave_initialize(SPI3_HOST, &bus, &sc, SPI_DMA_CH_AUTO));
    esp_rom_gpio_connect_out_signal(A, SPI2_CK_PAD_OUT_IDX, false, false);
    esp_rom_gpio_connect_out_signal(B, SPI2_D_PAD_OUT_IDX, false, false);
    esp_rom_gpio_connect_out_signal(D, SPI2_CS_PAD_OUT_IDX, false, false);
    esp_rom_gpio_connect_out_signal(C, SPI3_QO_PAD_OUT_IDX, false, false);
    for (int p = 0; p < 4; p++) {
        gpio_input_enable(A + p);
        gpio_output_enable(A + p);
    }
    uint8_t *b = heap_caps_aligned_calloc(64, 4, 64, MALLOC_CAP_DMA);
    memset(b, 0x11, 64);
    memset(b + 64, 0x22, 64);
    spi_slave_transaction_t st = {.length = 512, .tx_buffer = b, .rx_buffer = b + 128};
    TRY(spi_slave_queue_trans(SPI3_HOST, &st, 10));
    spi_transaction_t mt = {.length = 512, .tx_buffer = b + 64, .rx_buffer = b + 192};
    TRY(spi_device_transmit(m, &mt));
    spi_slave_transaction_t *done;
    esp_err_t e = spi_slave_get_trans_result(SPI3_HOST, &done, 10);
    printf("%s, the slave got %02x and the master %02x; ", esp_err_to_name(e), b[128], b[192]);
    return e == ESP_OK && b[128] == 0x22 && b[192] == 0x11;
}

static volatile int s_wrote;
static bool IRAM_ATTR i2c_wrote(i2c_slave_dev_handle_t h, const i2c_slave_rx_done_event_data_t *e, void *ctx)
{
    s_wrote = e->length ? e->buffer[0] : -1;
    return false;
}

static bool i2c_slave(void)
{
    i2c_slave_dev_handle_t s;
    i2c_slave_config_t sc = {.i2c_port = 1, .sda_io_num = A, .scl_io_num = B, .clk_source = I2C_CLK_SRC_DEFAULT, .send_buf_depth = 64, .receive_buf_depth = 64, .slave_addr = 0x42, .flags = {.enable_internal_pullup = 1}};
    TRY(i2c_new_slave_device(&sc, &s));
    i2c_slave_event_callbacks_t cb = {.on_receive = i2c_wrote};
    TRY(i2c_slave_register_event_callbacks(s, &cb, NULL));
    i2c_master_bus_handle_t b;
    i2c_master_bus_config_t bc = {.i2c_port = 0, .sda_io_num = A, .scl_io_num = B, .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags = {.enable_internal_pullup = 1}};
    TRY(i2c_new_master_bus(&bc, &b));
    i2c_master_dev_handle_t d;
    i2c_device_config_t dc = {.device_address = 0x42, .scl_speed_hz = 100000};
    TRY(i2c_master_bus_add_device(b, &dc, &d));
    uint8_t out[2] = {0x77, 1};
    TRY(i2c_master_transmit(d, out, 2, 50));
    vTaskDelay(2);
    printf("the slave got %02x; ", s_wrote);
    return s_wrote == 0x77;
}

/* With nobody on the bus: that nobody is what it finds, and at once. */
static bool i3c(void)
{
    i3c_master_bus_handle_t b;
    i3c_master_bus_config_t c = {.sda_io_num = 32, .scl_io_num = 33, .clock_source = I3C_MASTER_CLK_SRC_DEFAULT, .trans_queue_depth = 4, .i3c_scl_freq_hz_od = 600000, .i3c_scl_freq_hz_pp = 1000000, .entdaa_device_num = 1};
    TRY(i3c_new_master_bus(&c, &b));
    i3c_master_i3c_device_table_handle_t t = NULL;
    esp_err_t e = i3c_master_scan_devices_by_entdaa(b, &t);
    size_t n = 99;
    if (t) {
        i3c_master_get_device_count(t, &n);
    }
    printf("%s, %d devices; ", esp_err_to_name(e), (int)n);
    return n == 0 || e == ESP_ERR_NOT_FOUND;
}

static volatile uint32_t s_edges[2];
static volatile int s_edge;
static bool IRAM_ATTR captured(mcpwm_cap_channel_handle_t c, const mcpwm_capture_event_data_t *e, void *ctx)
{
    s_edges[s_edge++ & 1] = e->cap_value;
    return false;
}

static bool capture(void)
{
    ledc_timer_config_t lt = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_10_BIT, .timer_num = 0, .freq_hz = 1000, .clk_cfg = LEDC_AUTO_CLK};
    TRY(ledc_timer_config(&lt));
    ledc_channel_config_t lc = {.gpio_num = A, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = 512};
    TRY(ledc_channel_config(&lc));
    gpio_input_enable(A);
    mcpwm_cap_timer_handle_t t;
    mcpwm_capture_timer_config_t tc = {.group_id = 0, .clk_src = MCPWM_CAPTURE_CLK_SRC_DEFAULT};
    TRY(mcpwm_new_capture_timer(&tc, &t));
    mcpwm_cap_channel_handle_t c;
    mcpwm_capture_channel_config_t cc = {.gpio_num = A, .prescale = 1, .flags = {.pos_edge = 1}};
    TRY(mcpwm_new_capture_channel(t, &cc, &c));
    mcpwm_capture_event_callbacks_t cb = {.on_cap = captured};
    TRY(mcpwm_capture_channel_register_event_callbacks(c, &cb, NULL));
    TRY(mcpwm_capture_channel_enable(c));
    TRY(mcpwm_capture_timer_enable(t));
    TRY(mcpwm_capture_timer_start(t));
    vTaskDelay(pdMS_TO_TICKS(100));
    uint32_t hz = 0;
    mcpwm_capture_timer_get_resolution(t, &hz);
    int32_t apart = s_edges[1] - s_edges[0];
    printf("%d edges, %d ticks apart at %d Hz; ", s_edge, (int)(apart < 0 ? -apart : apart), (int)hz);
    apart = apart < 0 ? -apart : apart;
    return s_edge > 10 && apart > hz / 1000 * 95 / 100 && apart < hz / 1000 * 105 / 100;
}

/* The same with a pulse of the firmware's own: 3 ms and 7 ms. */
static bool capture_pulse(void)
{
    gpio_config_t g = {.pin_bit_mask = 1 << A, .mode = GPIO_MODE_INPUT_OUTPUT};
    gpio_config(&g);
    gpio_set_level(A, 0);
    mcpwm_cap_timer_handle_t t;
    mcpwm_capture_timer_config_t tc = {.group_id = 0, .clk_src = MCPWM_CAPTURE_CLK_SRC_DEFAULT};
    TRY(mcpwm_new_capture_timer(&tc, &t));
    mcpwm_cap_channel_handle_t c;
    mcpwm_capture_channel_config_t cc = {.gpio_num = A, .prescale = 1, .flags = {.pos_edge = 1, .neg_edge = 1}};
    TRY(mcpwm_new_capture_channel(t, &cc, &c));
    mcpwm_capture_event_callbacks_t cb = {.on_cap = captured};
    TRY(mcpwm_capture_channel_register_event_callbacks(c, &cb, NULL));
    TRY(mcpwm_capture_channel_enable(c));
    TRY(mcpwm_capture_timer_enable(t));
    TRY(mcpwm_capture_timer_start(t));
    esp_rom_delay_us(7000);
    gpio_set_level(A, 1);
    esp_rom_delay_us(3000);
    gpio_set_level(A, 0);
    esp_rom_delay_us(1000);
    uint32_t hz = 1;
    mcpwm_capture_timer_get_resolution(t, &hz);
    int us = (s_edges[1] - s_edges[0]) / (hz / 1000000);
    printf("%d edges, %d us apart; ", s_edge, us);
    return s_edge == 2 && us > 2950 && us < 3050;
}

static bool fade(void)
{
    ledc_timer_config_t t = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_10_BIT, .timer_num = 0, .freq_hz = 20000, .clk_cfg = LEDC_AUTO_CLK};
    TRY(ledc_timer_config(&t));
    ledc_channel_config_t c = {.gpio_num = A, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = 0};
    TRY(ledc_channel_config(&c));
    TRY(ledc_fade_func_install(0));
    TRY(ledc_set_fade_with_time(LEDC_LOW_SPEED_MODE, 0, 1000, 100));
    TRY(ledc_fade_start(LEDC_LOW_SPEED_MODE, 0, LEDC_FADE_NO_WAIT));
    vTaskDelay(pdMS_TO_TICKS(50));
    int half = ledc_get_duty(LEDC_LOW_SPEED_MODE, 0);
    vTaskDelay(pdMS_TO_TICKS(80));
    int end = ledc_get_duty(LEDC_LOW_SPEED_MODE, 0);
    printf("%d half way, %d at the end of 1000; ", half, end);
    return half > 300 && half < 700 && end == 1000;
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
    TRY(uart_set_pin(1, A, A, -1, -1));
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
    {"temperature sensor", temperature}, {"sigma-delta", sigma_delta}, {"dedicated GPIO", dedicated}, {"flexible glitch filter", glitch},
    {"pin glitch filter", pin_filter}, {"GPIO matrix inversion", inversion}, {"pin hold", hold}, {"TWAI", can}, {"ADC", adc},
    {"ADC by DMA", adc_dma}, {"RMT carrier", carrier}, {"BitScrambler", scrambler}, {"UART by DMA (UHCI)", uart_dma}, {"UART1", uart1},
    {"SPI slave", spi_slave}, {"I2C slave", i2c_slave}, {"I3C", i3c}, {"MCPWM capture of PWM", capture}, {"MCPWM capture of a pulse", capture_pulse}, {"LEDC fade", fade},
    {"async memcpy", memory_copy}, {"random", chance}, {"watchpoint", watchpoint},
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
