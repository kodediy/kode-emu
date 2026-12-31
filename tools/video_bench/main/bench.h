#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* The picture that everything is tried on: a multiple of 16 each way. */
#define W 240
#define H 160

typedef struct { uint8_t r, g, b; } rgb_t;

/* What the picture has at x, y: soft colours, and a square with hard edges. */
rgb_t picture(int x, int y);
uint16_t to_565(rgb_t c);
rgb_t from_565(uint16_t v);
/* BT.601, limited range: Y, U and V. */
void to_yuv(rgb_t c, int *y, int *u, int *v);

void *buffer(size_t size);
/* One line for each thing tried: right when @worst is not over @most. */
void verdict(const char *what, int worst, int most, int64_t us);

void try_jpeg(void);
void try_ppa(void);
void try_h264(void);
