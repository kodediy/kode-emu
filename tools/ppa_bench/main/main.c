/* SPDX-License-Identifier: MIT */
/* Which 24-bit copies the P4's PPA never ends, against kdrv_compose_unended(). Run from RAM. */
#include <stdio.h>
#include <string.h>
#include "driver/ppa.h"
#include "esp_cache.h"
#include "esp_heap_caps.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "hal/ppa_ll.h"
#define SIDE 420
#define ALIGNED(n) (((n) + 63) & ~63)
static uint8_t *src, *dst;
static ppa_client_handle_t srm;
static SemaphoreHandle_t done;
static bool cb(ppa_client_handle_t c, ppa_event_data_t *e, void *u) { BaseType_t w = 0; xSemaphoreGiveFromISR(done, &w); return w; }
static void busy(void *a)
{
    uint8_t *x = heap_caps_malloc(1 << 19, MALLOC_CAP_SPIRAM), *y = heap_caps_malloc(1 << 19, MALLOC_CAP_SPIRAM);
    for (;;) { memcpy(x, y, 1 << 19); taskYIELD(); }
}
static uint32_t left(uint32_t n, uint32_t u) { return n % u ? n % u : u; }
static bool unended(uint32_t w, uint32_t h, int s, uint32_t mb)
{
    uint32_t wo = w * s / 16, hl = left(h, mb) * s / 16;
    return (wo > 32 || h > mb) && left(wo, 32) * hl * 24 == 1536;
}
/* 0 right, 1 never ended, 2 wrong pixels, 3 refused */
static int one(uint32_t w, uint32_t h, int s, int turn)
{
    uint32_t wo = w * s / 16, ho = h * s / 16;
    if (turn) { uint32_t t = wo; wo = ho; ho = t; }
    uint32_t bytes = ALIGNED(wo * ho * 3);
    memset(dst, 0xEE, bytes);
    esp_cache_msync(dst, bytes, ESP_CACHE_MSYNC_FLAG_DIR_C2M);
    ppa_srm_oper_config_t c = {
        .in = {.buffer = src, .pic_w = SIDE, .pic_h = SIDE, .block_w = w, .block_h = h, .srm_cm = PPA_SRM_COLOR_MODE_RGB888},
        .out = {.buffer = dst, .buffer_size = bytes, .pic_w = wo, .pic_h = ho, .srm_cm = PPA_SRM_COLOR_MODE_RGB888},
        .rotation_angle = turn ? PPA_SRM_ROTATION_ANGLE_90 : PPA_SRM_ROTATION_ANGLE_0,
        .scale_x = s / 16.f, .scale_y = s / 16.f, .mode = PPA_TRANS_MODE_NON_BLOCKING};
    if (ppa_do_scale_rotate_mirror(srm, &c)) return 3;
    if (!xSemaphoreTake(done, pdMS_TO_TICKS(300))) return 1;
    if (s != 16 || turn) return 0;
    for (uint32_t y = 0; y < h; y++) if (memcmp(dst + y * w * 3, src + y * SIDE * 3, w * 3)) return 2;
    return 0;
}
void app_main(void)
{
    vTaskDelay(pdMS_TO_TICKS(4000));
    src = heap_caps_aligned_calloc(64, 1, ALIGNED(SIDE * SIDE * 3), MALLOC_CAP_SPIRAM);
    dst = heap_caps_aligned_calloc(64, 1, ALIGNED(SIDE * SIDE * 3 * 4), MALLOC_CAP_SPIRAM);
    for (int i = 0; i < SIDE * SIDE * 3; i++) src[i] = i * 7 + i / 1260;
    esp_cache_msync(src, ALIGNED(SIDE * SIDE * 3), ESP_CACHE_MSYNC_FLAG_DIR_C2M);
    done = xSemaphoreCreateBinary();
    ESP_ERROR_CHECK(ppa_register_client(&(ppa_client_config_t){.oper_type = PPA_OPERATION_SRM}, &srm));
    ppa_client_register_event_callbacks(srm, &(ppa_event_callbacks_t){.on_trans_done = cb});
    xTaskCreatePinnedToCore(busy, "busy", 4096, NULL, 1, NULL, 1);
    printf("PPA macro block %d\n", ppa_ll_srm_get_mb_size(&PPA) == PPA_LL_SRM_MB_SIZE_16_16 ? 16 : 32);
    static const int S[] = {16, 32, 8};
    int bad = 0, n = 0, skipped = 0;
    /* The ones said to end, both macro blocks considered: every one must. */
    for (int pass = 0; pass < 4 && !bad; pass++) {
        int s = pass == 3 ? 16 : S[pass];
        int64_t t = esp_timer_get_time();
        n = skipped = 0;
        for (int w = 2; w <= 140 && !bad; w += 1)
            for (int h = 2; h <= 70 && !bad; h += 1) {
                if (unended(w, h, s, 32) || unended(w, h, s, 16)) { skipped++; continue; }
                int r = one(w, h, s, pass == 3);
                n++;
                if (r) { printf("ENDED? %dx%d at %d/16 turn %d: %d\n", w, h, s, pass == 3, r); if (r == 1) bad = 1; }
            }
        printf("PASS %d (%d/16%s): %d copies said to end, %d left out, %d ms\n", pass, s, pass == 3 ? ", turned" : "", n, skipped, (int)((esp_timer_get_time() - t) / 1000));
        vTaskDelay(1);
    }
    /* The glass and rows of it. */
    for (int h = 1; h <= 420 && !bad; h++) if (!unended(410, h, 16, 32) && !unended(410, h, 16, 16)) { int r = one(410, h, 16, 0); if (r) { printf("WIDE 410x%d: %d\n", h, r); if (r == 1) bad = 1; } }
    printf("WIDE done\n");
    /* The ones said never to end, with the 32-row block: a first one that does not is the proof. */
    int ended = 0;
    for (int k = 0; k < 20 && !bad; k++)
        for (int w = 33; w <= 140 && !bad; w++)
            for (int h = 2; h <= 70 && !bad; h++)
                if (unended(w, h, 16, 32)) { int r = one(w, h, 16, 0); if (r) { printf("NEVER %dx%d: %d after %d that ended\n", w, h, r, ended); bad = 1; } else ended++; }
    printf("%d said never to end did end\nBENCH done\n", ended);
    for (;;) vTaskDelay(1000);
}
