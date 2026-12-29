/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file line.h
 * @brief The three eyes that look at the floor: where the line is, and whether there is a mark across it.
 */
#ifndef LINE_H_
#define LINE_H_

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---- What they see ---- */

/** @brief One look at the floor. */
typedef struct {
    bool  seen;     /**< There is a line under them.                                          */
    bool  mark;     /**< Both outer eyes see black: a mark across the line.                   */
    float off_mm;   /**< Where the line is, to the left. With none, past the side it went to. */
} line_t;

/* ---- Calls ---- */

/**
 * @brief Find the eyes' pins, which depend on how the module sits. Call it with the module there.
 * @param left   The left eye's place on the module's header, a ROBOTICS_BSP_POSITION_*.
 * @param middle The middle one's.
 * @param right  The right one's.
 */
void line_begin(uint8_t left, uint8_t middle, uint8_t right);

/**
 * @brief Look down. Returns at once. Each eye learns its own white and black as it goes.
 * @param line What was seen last; receives what is seen now.
 */
void line_look(line_t *line);

#ifdef __cplusplus
}
#endif

#endif /* LINE_H_ */
