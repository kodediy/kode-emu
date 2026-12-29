/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file app_main.c
 * @brief The app's entry point: bring the system and the screen up, then start the app's Active Object.
 */
#include "kode.h"

#include "app_ao.h"
#include "screen.h"

/* The name on the launcher's pill and up to four categories from the catalog's categories.txt. */
KODE_APP_MANIFEST("Line follower", "tools");

/**
 * @brief ESP-IDF's entry point.
 */
void app_main(void)
{
    /* First, always: nothing may post to an Active Object before its queue exists. */
    kode_init();

    screen_begin("Line follower");
    /* On the battery J3 has no 5 V until they are asked for. With USB in this
     * is refused, and the cable feeds the motors. It waits, so it is asked here. */
    (void)kode_pin_power_5v(true);

    AppAo_ctor();
    AppAo_start();
}
