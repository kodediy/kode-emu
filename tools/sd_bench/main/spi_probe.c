/* SPDX-License-Identifier: MIT */
/* Why SPI stops above 20 MHz on a Kode Dot: the card's answers bit by bit,
 * before and after it is moved to high speed, at every clock and with the
 * chip sampling a half clock earlier or later. Only reads. */
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include "driver/gpio.h"
#include "driver/sdspi_host.h"
#include "driver/spi_master.h"
#include "sd_protocol_defs.h"
#include "sdmmc_cmd.h"

#define D0 39
#define D3 42
#define CLK 43
#define CMD 44
#define T 64
#define MOST (12 * 1024)

static int bit(const uint8_t *b, int i) { return b[i >> 3] >> (7 - (i & 7)) & 1; }
static uint8_t byte_at(const uint8_t *b, int i)
{
    uint8_t v = 0;
    for (int k = 0; k < 8; k++) v = v << 1 | bit(b, i + k);
    return v;
}
static uint16_t crc16(const uint8_t *d, int n)
{
    uint16_t c = 0;
    while (n--) { c ^= *d++ << 8; for (int k = 0; k < 8; k++) c = c & 0x8000 ? c << 1 ^ 0x1021 : c << 1; }
    return c;
}

/* One command that brings a block of n bytes, read as a string of bits, so
 * that an answer that comes a bit early or late is found where it is. */
typedef struct { int r1_at, r1, data_at; bool crc; } ans_t;
static ans_t ask(spi_device_handle_t d, uint8_t *rx, uint8_t *tx, int cmd, uint32_t arg, int n)
{
    ans_t a = {-1, -1, -1, false};
    uint8_t c[6] = {0x40 | cmd, arg >> 24, arg >> 16, arg >> 8, arg, 0}, crc = 0;
    static uint8_t out[514];
    for (int i = 0; i < 40; i++) { crc = crc << 1 | bit(c, i); if (crc & 0x80) crc ^= 0x89; }
    for (int i = 0; i < 7; i++) { crc <<= 1; if (crc & 0x80) crc ^= 0x89; }
    c[5] = crc << 1 | 1;
    memset(tx, 0xff, 2 * T);
    memcpy(tx, c, 6);
    int got = 0, scan = 48;
    gpio_set_level(D3, 0);
    while (got + T <= MOST) {
        spi_transaction_t t = {.length = T * 8, .tx_buffer = got ? tx + T : tx, .rx_buffer = rx + got};
        if (spi_device_polling_transmit(d, &t)) break;
        got += T;
        if (a.r1_at < 0) {
            for (; scan < got * 8 - 8 && bit(rx, scan); scan++) {}
            if (scan >= got * 8 - 8) continue;
            a.r1_at = scan; a.r1 = byte_at(rx, scan); scan += 8;
        }
        if (a.data_at < 0) {
            for (; scan < got * 8 && bit(rx, scan); scan++) {}
            if (scan >= got * 8) continue;
            a.data_at = scan + 1;
        }
        if (got * 8 >= a.data_at + (n + 2) * 8) {
            for (int i = 0; i < n + 2; i++) out[i] = byte_at(rx, a.data_at + i * 8);
            a.crc = crc16(out, n) == (out[n] << 8 | out[n + 1]);
            break;
        }
    }
    gpio_set_level(D3, 1);
    spi_transaction_t t = {.length = 64, .tx_buffer = tx + T, .rx_buffer = rx + MOST};
    spi_device_polling_transmit(d, &t);
    return a;
}

void spi_probe(sd_pwr_ctrl_handle_t ldo, uint8_t *buf, void (*power_cycle)(void))
{
    static const int KHZ[] = {400, 10000, 20000, 26667, 40000};
    uint8_t *tx = buf + MOST + T;
    for (int hs = 0; hs < 2; hs++) {
        power_cycle();
        spi_bus_config_t b = {.mosi_io_num = CMD, .miso_io_num = D0, .sclk_io_num = CLK, .quadwp_io_num = -1,
                              .quadhd_io_num = -1, .max_transfer_sz = 4096};
        ESP_ERROR_CHECK(spi_bus_initialize(SPI2_HOST, &b, SDSPI_DEFAULT_DMA));
        gpio_pullup_en(D0);
        sdspi_device_config_t s = SDSPI_DEVICE_CONFIG_DEFAULT();
        s.gpio_cs = D3; s.host_id = SPI2_HOST;
        sdspi_dev_handle_t h;
        sdspi_host_init();
        ESP_ERROR_CHECK(sdspi_host_init_device(&s, &h));
        sdmmc_host_t host = SDSPI_HOST_DEFAULT();
        host.slot = h; host.pwr_ctrl_handle = ldo;
        static sdmmc_card_t card;
        esp_err_t e = sdmmc_card_init(&host, &card);
        printf("BENCH spi probe, card %s high speed: %s\n", hs ? "moved to" : "not in", esp_err_to_name(e));
        if (e == ESP_OK && hs) {
            sdmmc_command_t sw = {.opcode = MMC_SWITCH, .arg = 0x80fffff1, .flags = SCF_CMD_ADTC | SCF_CMD_READ | SCF_RSP_R1,
                                  .data = buf, .datalen = 64, .blklen = 64, .buflen = 64, .timeout_ms = 1000};
            e = host.do_transaction(h, &sw);
            if (e == ESP_OK) e = sw.error;
            printf("BENCH   the switch: %s, the card says function %d (1 is high speed)\n", esp_err_to_name(e), buf[16] & 15);
        }
        for (int i = 0; e == ESP_OK && i < 5; i++) for (int late = 0; late < 2; late++) {
            spi_device_interface_config_t c = {.clock_speed_hz = KHZ[i] * 1000, .mode = 0, .spics_io_num = -1, .queue_size = 1,
                                               .sample_point = late ? SPI_SAMPLING_POINT_PHASE_1 : SPI_SAMPLING_POINT_PHASE_0};
            spi_device_handle_t d;
            esp_err_t x = spi_bus_add_device(SPI2_HOST, &c, &d);
            if (x) { printf("BENCH   %d kHz sample %d: %s\n", KHZ[i], late, esp_err_to_name(x)); continue; }
            int real = 0, r1[8] = {0}, data[8] = {0}, crc = 0, zero = 0, none = 0, n = KHZ[i] < 1000 ? 10 : 200;
            spi_device_get_actual_freq(d, &real);
            ask(d, buf, tx, 9, 0, 16); /* the CSD: always the same 16 bytes */
            printf("BENCH   %5d kHz, sample %d, the CSD:", real, late);
            for (int k = 6; k < 38; k++) printf(" %02x", buf[k]);
            printf("\n");
            for (int k = 0; k < n; k++) {
                ans_t a = ask(d, buf, tx, 17, 8192 + k * 97, 512);
                if (a.data_at < 0) { none++; continue; }
                r1[a.r1_at & 7]++; data[a.data_at & 7]++; zero += a.r1 == 0; crc += a.crc;
            }
            printf("BENCH   %5d kHz, sample %d: %d of %d blocks right by their CRC, %d say R1 0, %d no answer; R1 begins at bit",
                   real, late, crc, n, zero, none);
            for (int k = 0; k < 8; k++) if (r1[k]) printf(" %d:%d", k, r1[k]);
            printf("; data at bit");
            for (int k = 0; k < 8; k++) if (data[k]) printf(" %d:%d", k, data[k]);
            printf("\n");
            spi_bus_remove_device(d);
        }
        sdspi_host_deinit();
        spi_bus_free(SPI2_HOST);
    }
    power_cycle();
}
