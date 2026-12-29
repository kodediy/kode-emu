/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file screen.h
 * @brief The one line of text on the glass, repeated on the console.
 */
#ifndef SCREEN_H_
#define SCREEN_H_

#include <stdint.h>

#include "kode_defs.h"

#ifdef __cplusplus
extern "C" {
#endif

/* ---- Calls ---- */

/**
 * @brief Put the screen on the glass. It waits: call it from app_main(), after kode_init().
 * @param title The title above the text.
 */
void screen_begin(char const *title);

/**
 * @brief A worker's job: show a text and print it on the console. It waits.
 * @param arg   The text, a constant: it is read when the job runs.
 * @param value Unused.
 * @return KODE_OK; KODE_ERROR when the screen did not take it.
 */
kode_status_t screen_say(void *arg, uint32_t *value);

#ifdef __cplusplus
}
#endif

#endif /* SCREEN_H_ */
