/* SPDX-License-Identifier: MIT */
/* The Kode Dot's microSD by every road its pins allow: 4 lines, 1 line, SPI,
 * each at every clock. Works through files of its own, in a folder of its own,
 * and removes them. Never writes a raw sector, and never formats, but for the one
 * card BENCH_FORMAT names, and only if it has no file system that mounts. */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include "driver/gpio.h"
#include "driver/sdmmc_host.h"
#include "driver/sdspi_host.h"
#include "esp_heap_caps.h"
#include "esp_log.h"
#include "esp_timer.h"
#include "esp_vfs_fat.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "sd_pwr_ctrl_by_on_chip_ldo.h"
#include "sdmmc_cmd.h"

#ifndef BENCH_MB
#define BENCH_MB 1
#endif
#define D0 39
#define D1 40
#define D2 41
#define D3 42
#define CLK 43
#define CMD 44
#define PWR 22 /* the card's supply, on when low */
#define DIR_ "/sdcard/kodebnch"
#define CHUNK (32 * 1024)

static sd_pwr_ctrl_handle_t s_ldo;
static uint8_t *s_buf;
static bool s_format; /* this very card may be formatted */
static int s_mb = BENCH_MB, s_div = 1; /* 400 kHz takes a sixteenth of it */

void spi_probe(sd_pwr_ctrl_handle_t ldo, uint8_t *buf, void (*power_cycle)(void));

typedef enum { SDIO4, SDIO1, SPI } road_t;
static const char *const ROAD[] = {"4bit", "1bit", "spi"};

static void power_cycle(void)
{
    const int pins[] = {D0, D1, D2, D3, CLK, CMD};
    for (int i = 0; i < 6; i++) {
        gpio_reset_pin(pins[i]);
        gpio_set_direction(pins[i], GPIO_MODE_OUTPUT);
        gpio_set_level(pins[i], 0); /* or the card stays fed through them */
    }
    gpio_reset_pin(PWR);
    gpio_set_direction(PWR, GPIO_MODE_OUTPUT);
    gpio_set_level(PWR, 1);
    vTaskDelay(pdMS_TO_TICKS(300));
    gpio_set_level(PWR, 0);
    for (int i = 0; i < 6; i++) gpio_reset_pin(pins[i]);
    vTaskDelay(pdMS_TO_TICKS(100));
}

static void fill(uint8_t *b, size_t n, uint32_t seed)
{
    uint32_t *w = (uint32_t *)b, x = seed * 2654435761u + 1;
    for (size_t i = 0; i < n / 4; i++) { x ^= x << 13; x ^= x >> 17; x ^= x << 5; w[i] = x; }
}

typedef struct { int64_t sum, max; int n, over[4]; } lat_t; /* 10, 50, 100, 250 ms */
static void lat(lat_t *l, int64_t us)
{
    static const int LIM[] = {10000, 50000, 100000, 250000};
    l->sum += us; l->n++;
    if (us > l->max) l->max = us;
    for (int i = 0; i < 4; i++) if (us > LIM[i]) l->over[i]++;
}
static void show(const char *what, const lat_t *l, int64_t bytes)
{
    printf("BENCH   %-12s %7.0f KB/s  mean %6.2f ms  worst %7.2f ms  over 10/50/100/250 ms: %d/%d/%d/%d of %d\n", what,
           bytes / 1024.0 / (l->sum / 1e6), l->sum / 1000.0 / l->n, l->max / 1000.0, l->over[0], l->over[1],
           l->over[2], l->over[3], l->n);
}

static bool files(sdmmc_card_t *card)
{
    const char *big = DIR_ "/big.bin";
    char name[48];
    int64_t t;
    bool ok = true;
    mkdir(DIR_, 0777);
    int fd = open(big, O_CREAT | O_TRUNC | O_WRONLY, 0666);
    if (fd < 0) { printf("BENCH   cannot open: %s\n", strerror(errno)); return false; }
    lat_t w = {0}, r = {0}, s = {0}, c = {0}, raw = {0};
    int chunks = s_mb * 1024 * 1024 / CHUNK / s_div;
    for (int i = 0; i < chunks; i++) {
        fill(s_buf, CHUNK, i);
        t = esp_timer_get_time();
        if (write(fd, s_buf, CHUNK) != CHUNK) { printf("BENCH   write failed at %d: %s\n", i, strerror(errno)); ok = false; break; }
        lat(&w, esp_timer_get_time() - t);
    }
    t = esp_timer_get_time(); fsync(fd); w.sum += esp_timer_get_time() - t;
    close(fd);
    if (ok) show("write 32K", &w, (int64_t)w.n * CHUNK);
    fd = open(big, O_RDONLY);
    uint8_t *want = heap_caps_malloc(CHUNK, MALLOC_CAP_DEFAULT);
    for (int i = 0; ok && i < chunks; i++) {
        t = esp_timer_get_time();
        int got = read(fd, s_buf, CHUNK);
        lat(&r, esp_timer_get_time() - t);
        fill(want, CHUNK, i);
        if (got != CHUNK || memcmp(want, s_buf, CHUNK)) { printf("BENCH   read back WRONG at %d (%d)\n", i, got); ok = false; }
    }
    close(fd); free(want);
    if (ok) show("read 32K", &r, (int64_t)r.n * CHUNK);
    /* A log line at a time, kept each time: what costs an app its pauses. */
    snprintf(name, sizeof name, DIR_ "/log.txt");
    fd = open(name, O_CREAT | O_TRUNC | O_WRONLY, 0666);
    for (int i = 0; ok && i < 20 * s_mb && i < 300; i++) {
        t = esp_timer_get_time();
        if (write(fd, s_buf, 512) != 512 || fsync(fd)) ok = false;
        lat(&s, esp_timer_get_time() - t);
    }
    close(fd);
    if (ok) show("512+sync", &s, (int64_t)s.n * 512);
    for (int i = 0; ok && i < 8 * s_mb && i < 64; i++) {
        snprintf(name, sizeof name, DIR_ "/f%d.bin", i);
        t = esp_timer_get_time();
        fd = open(name, O_CREAT | O_TRUNC | O_WRONLY, 0666);
        if (fd < 0 || write(fd, s_buf, 4096) != 4096 || close(fd)) ok = false;
        lat(&c, esp_timer_get_time() - t);
    }
    if (ok) show("new 4K file", &c, (int64_t)c.n * 4096);
    for (int i = 0; ok && i < chunks; i++) { /* what the bus gives with no file system: only read */
        t = esp_timer_get_time();
        if (sdmmc_read_sectors(card, s_buf, 32768 + i * (CHUNK / 512), CHUNK / 512)) ok = false;
        lat(&raw, esp_timer_get_time() - t);
    }
    if (ok) show("raw read 32K", &raw, (int64_t)raw.n * CHUNK);
    DIR *d = opendir(DIR_);
    for (struct dirent *e; d && (e = readdir(d));) { snprintf(name, sizeof name, DIR_ "/%.20s", e->d_name); unlink(name); }
    if (d) closedir(d);
    rmdir(DIR_);
    return ok;
}

/* Who the card says it is, and what it promises. Only read. */
static void identify(bool look)
{
    s_format = false;
    sdmmc_host_t h = SDMMC_HOST_DEFAULT();
    h.slot = SDMMC_HOST_SLOT_0; h.pwr_ctrl_handle = s_ldo;
    sdmmc_slot_config_t s = SDMMC_SLOT_CONFIG_DEFAULT();
    s.width = 4;
    s.flags |= SDMMC_SLOT_FLAG_INTERNAL_PULLUP;
    static sdmmc_card_t c;
    power_cycle();
    ESP_ERROR_CHECK(sdmmc_host_init());
    ESP_ERROR_CHECK(sdmmc_host_init_slot(h.slot, &s));
    esp_err_t e = sdmmc_card_init(&h, &c);
    printf("BENCH card: %s\n", esp_err_to_name(e));
    if (e == ESP_OK) {
        printf("BENCH   maker 0x%02x, oem 0x%04x, name '%.7s', revision 0x%02x, made %d-%02d, %" PRIu64 " MB, asks for UHS-I %d\n",
               c.cid.mfg_id, c.cid.oem_id, c.cid.name, c.cid.revision, 2000 + ((c.cid.date >> 4) & 0xff), c.cid.date & 15,
               (uint64_t)c.csd.capacity * c.csd.sector_size >> 20, (int)((c.ocr >> 24) & 1));
        char who[48];
        snprintf(who, sizeof who, "%02x-%.7s-%d-%02d-%" PRIu64, c.cid.mfg_id, c.cid.name, 2000 + ((c.cid.date >> 4) & 0xff),
                 c.cid.date & 15, (uint64_t)c.csd.capacity * c.csd.sector_size >> 20);
#ifdef BENCH_FORMAT
        s_format = !strcmp(who, BENCH_FORMAT);
#endif
        printf("BENCH   it is %s, %s be formatted\n", who, s_format ? "MAY" : "will not");
        if (!look) { sdmmc_host_deinit(); return; }
        sdmmc_command_t app = {.opcode = 55, .arg = (uint32_t)c.rca << 16, .flags = SCF_CMD_AC | SCF_RSP_R1, .timeout_ms = 1000};
        sdmmc_command_t st = {.opcode = 13, .flags = SCF_CMD_ADTC | SCF_CMD_READ | SCF_RSP_R1, .data = s_buf, .datalen = 64,
                              .blklen = 64, .buflen = 512, .timeout_ms = 1000};
        if (!h.do_transaction(h.slot, &app) && !h.do_transaction(h.slot, &st)) {
            static const int CLASS[] = {0, 2, 4, 6, 10};
            printf("BENCH   class %d, UHS grade U%d, video V%d, apps A%d\n", s_buf[8] < 5 ? CLASS[s_buf[8]] : -1, s_buf[14] >> 4,
                   s_buf[15], s_buf[21] & 15);
        }
        if (!sdmmc_read_sectors(&c, s_buf, 0, 1)) {
            uint32_t at;
            memcpy(&at, s_buf + 454, 4);
            printf("BENCH   first partition: type 0x%02x at sector %" PRIu32, s_buf[450], at);
            if (!sdmmc_read_sectors(&c, s_buf, at, 1)) printf(", '%.8s' '%.8s'", s_buf + 3, s_buf + 82);
            printf("\n");
        }
        /* Is there anything on it? A look at 2000 places from end to end. */
        int blank = 0, full = 0, missed = 0;
        int64_t t = esp_timer_get_time();
        for (int i = 0; i < 2000; i++) {
            if (sdmmc_read_sectors(&c, s_buf, (uint64_t)(c.csd.capacity - 64) * i / 1999, 64)) { missed++; continue; }
            bool same = (s_buf[0] == 0 || s_buf[0] == 0xff) && !memcmp(s_buf, s_buf + 1, CHUNK - 1);
            if (same) blank++; else full++;
        }
        printf("BENCH   of 2000 places %d are blank, %d hold something, %d do not read; %d lines at %d kHz, %lld ms\n", blank, full,
               missed, 1 << c.log_bus_width, (int)c.real_freq_khz, (long long)(esp_timer_get_time() - t) / 1000);
    }
    sdmmc_host_deinit();
}

static bool one(road_t road, int khz, bool cycle, bool first)
{
    sdmmc_card_t *card = NULL;
    esp_err_t e;
    bool ok = false;
    s_div = khz <= 400 ? 16 : 1;
    if (s_format) identify(false); /* still the same card? */
    if (cycle) power_cycle();
    esp_vfs_fat_sdmmc_mount_config_t m = {.format_if_mount_failed = s_format, .max_files = 4,
                                          .allocation_unit_size = 32 * 1024};
    spi_host_device_t bus = SPI2_HOST;
    if (road == SPI) {
        sdmmc_host_t h = SDSPI_HOST_DEFAULT();
        h.slot = bus; h.max_freq_khz = khz; h.pwr_ctrl_handle = s_ldo;
        spi_bus_config_t b = {.mosi_io_num = CMD, .miso_io_num = D0, .sclk_io_num = CLK, .quadwp_io_num = -1,
                              .quadhd_io_num = -1, .max_transfer_sz = CHUNK};
        e = spi_bus_initialize(bus, &b, SDSPI_DEFAULT_DMA);
        if (e) { printf("BENCH spi bus: %s\n", esp_err_to_name(e)); return false; }
        gpio_pullup_en(D0); gpio_pullup_en(D1); gpio_pullup_en(D2);
        sdspi_device_config_t s = SDSPI_DEVICE_CONFIG_DEFAULT();
        s.gpio_cs = D3; s.host_id = bus;
        e = esp_vfs_fat_sdspi_mount("/sdcard", &h, &s, &m, &card);
    } else {
        sdmmc_host_t h = SDMMC_HOST_DEFAULT();
        h.slot = SDMMC_HOST_SLOT_0; h.max_freq_khz = khz; h.pwr_ctrl_handle = s_ldo;
        sdmmc_slot_config_t s = SDMMC_SLOT_CONFIG_DEFAULT();
        s.width = road == SDIO4 ? 4 : 1;
        s.flags |= SDMMC_SLOT_FLAG_INTERNAL_PULLUP;
        e = esp_vfs_fat_sdmmc_mount("/sdcard", &h, &s, &m, &card);
    }
    printf("BENCH %s asked %d kHz%s: %s", ROAD[road], khz, cycle ? "" : " (no power cycle)", esp_err_to_name(e));
    if (e == ESP_OK) {
        uint64_t total = 0, avail = 0;
        printf(", got %d kHz, %d line(s)%s, uhs %d\n", (int)card->real_freq_khz, 1 << card->log_bus_width, card->is_ddr ? " DDR" : "", (int)card->is_uhs1);
        if (first) {
            sdmmc_card_print_info(stdout, card);
            esp_vfs_fat_info("/sdcard", &total, &avail);
            printf("BENCH volume %" PRIu64 " MB, free %" PRIu64 " MB, AU %d KB\n", total >> 20, avail >> 20, (int)card->ssr.alloc_unit_kb);
        }
        ok = files(card);
        if (ok) s_format = false; /* once is enough */
        printf("BENCH   -> %s\n", ok ? "OK" : "FAILED");
        esp_vfs_fat_sdcard_unmount("/sdcard", card);
    } else printf("\n");
    if (road == SPI) spi_bus_free(bus);
    fflush(stdout);
    return ok;
}

void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(4000)); /* for somebody to be listening */
    esp_log_level_set("*", ESP_LOG_WARN);
    s_buf = heap_caps_aligned_alloc(64, CHUNK, MALLOC_CAP_DMA | MALLOC_CAP_INTERNAL);
    sd_pwr_ctrl_ldo_config_t l = {.ldo_chan_id = 4};
    ESP_ERROR_CHECK(sd_pwr_ctrl_new_on_chip_ldo(&l, &s_ldo));
    printf("BENCH start, %d MB a file\n", BENCH_MB);
    identify(true);
#ifdef BENCH_SPI
    spi_probe(s_ldo, s_buf, power_cycle);
    printf("BENCH done\n");
    while (1) vTaskDelay(1000);
#endif
    /* Some counterfeit cards read on four lines and take no write there. They
     * are asked once more, slowly, and then left alone: each miss may cost. */
    bool four = one(SDIO4, 40000, true, true);
    if (four) {
        one(SDIO4, 20000, true, false);
        one(SDIO4, 10000, true, false);
    }
    one(SDIO4, 400, true, false);
    road_t best = four ? SDIO4 : SDIO1;
    one(SDIO1, 40000, true, false);
    one(SDIO1, 20000, true, false);
    one(SDIO1, 400, true, false);
    one(SPI, 400, true, false);
    one(SPI, 10000, true, false);
    one(SPI, 20000, true, false);
    one(SPI, 26667, true, false);
    one(SPI, 40000, true, false);
#ifdef BENCH_LONG_MB
    /* Long enough for the pauses a card makes when it tidies itself up. */
    s_mb = BENCH_LONG_MB;
    one(best, 40000, true, false);
    s_mb = 1;
#endif
    /* Not a road but a question: is the card there if nobody drives its supply? */
    power_cycle();
    gpio_set_level(PWR, 1);
    vTaskDelay(pdMS_TO_TICKS(300));
    gpio_reset_pin(PWR);
    gpio_pullup_dis(PWR);
    vTaskDelay(pdMS_TO_TICKS(500));
    printf("BENCH with GPIO22 left alone: ");
    one(best, 20000, false, false);
    power_cycle();
    printf("BENCH done\n");
    while (1) vTaskDelay(1000);
}
