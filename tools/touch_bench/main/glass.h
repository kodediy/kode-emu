/* SPDX-License-Identifier: MIT */
/* The glass, written straight into the memory of its panel, a CO5300: no video and no picture kept here. */
#pragma once
#include <stdint.h>

enum { W = 410, H = 502 };
/* Red, green and blue as this link takes them: red in the low five bits. */
#define COLOUR(r, g, b) ((uint16_t)((b) >> 3 << 11 | (g) >> 2 << 5 | (r) >> 3))

/* After the reset that is the touch's too, with the expander's P7 high. */
void glass_up(void);
/* The scene: what @step asks, how many are left, or -1, and the word below, or -1. */
void glass_step(int step, int left, int word);
/* A word below, and how many are left. */
void glass_word(int left, int word);
/* Where a finger is, and all of them away. */
void glass_finger(int x, int y);
void glass_wipe(void);
enum { LEFT_WORD, DONE_WORD, NOW_WORD, SKIP_WORD };
