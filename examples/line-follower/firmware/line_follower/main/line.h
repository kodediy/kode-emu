/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file line.h
 * @brief The three eyes that look at the floor: where the line is, and whether there is a mark across it.
 */
#ifndef LINE_H_
#define LINE_H_

#include <stdbool.h>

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
 */
void line_begin(void);

/**
 * @brief Look down. Returns at once. Each eye learns its own white and black as it goes.
 * @param line What was seen last; receives what is seen now.
 */
void line_look(line_t *line);

#ifdef __cplusplus
}
#endif

#endif /* LINE_H_ */
