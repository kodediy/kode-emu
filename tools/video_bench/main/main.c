/* The ESP32-P4's picture hardware, tried on its own: each result is compared
 * with the same thing done by the processor. */
#include "bench.h"

#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>

#include "esp_heap_caps.h"
#include "esp_timer.h"

static int s_tried, s_wrong;

rgb_t picture(int x, int y)
{
    if (x >= 64 && x < 112 && y >= 48 && y < 96) {
        return (rgb_t){250, 30, 60};
    }
    return (rgb_t){(uint8_t)(x * 255 / (W - 1)), (uint8_t)(y * 255 / (H - 1)), (uint8_t)(128 + (x - y) / 4)};
}

uint16_t to_565(rgb_t c)
{
    return (uint16_t)((c.r >> 3) << 11 | (c.g >> 2) << 5 | c.b >> 3);
}

rgb_t from_565(uint16_t v)
{
    int const r = v >> 11, g = v >> 5 & 63, b = v & 31;
    return (rgb_t){(uint8_t)(r << 3 | r >> 2), (uint8_t)(g << 2 | g >> 4), (uint8_t)(b << 3 | b >> 2)};
}

void to_yuv(rgb_t c, int *y, int *u, int *v)
{
    *y = (66 * c.r + 129 * c.g + 25 * c.b + 128) / 256 + 16;
    *u = (-38 * c.r - 74 * c.g + 112 * c.b + 128) / 256 + 128;
    *v = (112 * c.r - 94 * c.g - 18 * c.b + 128) / 256 + 128;
}

void *buffer(size_t size)
{
    void *const p = heap_caps_aligned_calloc(128, 1, (size + 127) & ~127U, MALLOC_CAP_SPIRAM);
    if (!p) {
        printf("no memory for %u\n", (unsigned)size);
        abort();
    }
    return p;
}

void verdict(const char *what, int worst, int most, int64_t us)
{
    s_tried++;
    bool const right = worst >= 0 && worst <= most;
    s_wrong += !right;
    printf("%s %-34s off by %d (%d at most) in %" PRId64 " us\n", right ? "ok " : "BAD", what, worst, most, us);
}

void app_main(void)
{
    try_ppa();
    try_jpeg();
    try_h264();
    printf("done: %d tried, %d wrong\n", s_tried, s_wrong);
}
