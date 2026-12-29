/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file screen.c
 * @brief The one line of text on the glass, repeated on the console.
 */
#include "screen.h"

#include "kode.h"

static kode_widget_t s_text;   /**< The text under the title. */

void screen_begin(char const *title)
{
    (void)kode_screen_new(title);
    s_text = kode_screen_add_text("Hello");
}

kode_status_t screen_say(void *arg, uint32_t *value)
{
    char const * const text = (char const *)arg;
    kode_status_t      rc   = KODE_OK;

    *value = 0U;
    kode_print("%s", text);
    if ( !kode_widget_set_text(s_text, "%s", text) )
    {
        rc = KODE_ERROR;
    }
    return rc;
}
