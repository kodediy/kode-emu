/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file dimmer_main.c
 * @brief A light with a knob: the knob dims it, the button turns it on and off.
 *
 * Wired as hardware/circuit.json says, by the numbers printed on the Maker
 * module: the button on GPIO14, the knob on GPIO21 (an analog pin) and the LED,
 * through a resistor, on GPIO11.
 */
#include <stdbool.h>
#include <stdint.h>

#include "kode.h"

#define BUTTON_PIN   14U     /**< Low while it is held.                       */
#define KNOB_PIN     21U     /**< The potentiometer's middle: 0 to 3.3 V.     */
#define LED_PIN      11U     /**< The LED, dimmed by PWM.                     */

#define KNOB_FULL_MV 3300U   /**< The knob at the end of its travel.          */
#define LED_HZ       1000U   /**< Fast enough that a LED does not flicker.    */
#define PERIOD_MS    50U     /**< How often the pins are read.                */

KODE_APP_MANIFEST("Dimmer", "example");

void app_main(void)
{
    kode_init();

    kode_screen_new("Dimmer");
    kode_widget_t value = kode_screen_add_value("0", "% light");
    kode_widget_t state = kode_screen_add_text("On");

    uint32_t shown = 101U;     /* no percentage yet */
    bool on = true;
    bool held = false;

    for ( ;; )
    {
        bool now = !kode_pin_read(BUTTON_PIN);
        if ( now && !held )
        {
            on = !on;
            (void)kode_widget_set_text(state, on ? "On" : "Off");
            kode_print("light %s", on ? "on" : "off");
        }
        held = now;

        uint32_t mv = kode_pin_read_analog(KNOB_PIN);
        uint32_t pct = (mv >= KNOB_FULL_MV) ? 100U : (mv * 100U) / KNOB_FULL_MV;
        pct = on ? pct : 0U;
        if ( pct != shown )
        {
            shown = pct;
            (void)kode_widget_set_text(value, "%u", (unsigned)pct);
            (void)kode_pin_write_pwm(LED_PIN, LED_HZ, (uint8_t)pct);
        }

        kode_delay(PERIOD_MS);
    }
}
