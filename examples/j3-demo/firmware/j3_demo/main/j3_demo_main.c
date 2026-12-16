/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file j3_demo_main.c
 * @brief kode-emu's J3 demo: a knob dims a LED and turns a servo, a button is counted.
 *
 * What bench.json puts on the expansion header J3, by the IO numbers printed on
 * the case: a push button on IO14, a potentiometer on IO21 (an analog pin), a
 * LED on IO11 and an SG90 servo on IO12. Change a number below and press Run.
 */
#include <stdbool.h>
#include <stdint.h>

#include "kode.h"

#define BUTTON_PIN  14U      /**< The push button: low while it is held.      */
#define KNOB_PIN    21U      /**< The potentiometer's wiper: 0 to 3.3 V.      */
#define LED_PIN     11U      /**< The LED, dimmed by PWM.                     */
#define SERVO_PIN   12U      /**< The servo's signal: a pulse every 20 ms.    */

#define KNOB_FULL_MV 3300U   /**< The wiper at the end of its travel.         */
#define LED_HZ       1000U   /**< Fast enough that a LED does not flicker.    */
#define SERVO_HZ     50U     /**< A hobby servo's frame: 20 ms.               */
#define SERVO_MIN    3U      /**< Duty, %, at one end of its travel.          */
#define SERVO_SPAN   9U      /**< Duty, %, from one end to the other.         */
#define PERIOD_MS    50U     /**< How often the pins are read.                */
#define BUZZ_MS      300U    /**< How long a buzz lasts.                      */

KODE_APP_MANIFEST("J3 demo", "example");

void app_main(void)
{
    kode_init();

    kode_screen_new("J3 demo");
    kode_widget_t knob = kode_screen_add_value("0", "% knob");
    kode_widget_t button = kode_screen_add_text("Button: not pressed yet");
    kode_widget_t led = kode_screen_add_text("LED off");

    uint32_t presses = 0U;
    uint32_t shown = 101U;     /* no percentage yet */
    bool held = false;

    for ( ;; )
    {
        uint32_t mv = kode_pin_read_analog(KNOB_PIN);
        uint32_t pct = (mv >= KNOB_FULL_MV) ? 100U : (mv * 100U) / KNOB_FULL_MV;

        if ( pct != shown )
        {
            shown = pct;
            (void)kode_widget_set_text(knob, "%u", (unsigned)pct);
            (void)kode_widget_set_text(led, "LED at %u %%", (unsigned)pct);
            (void)kode_pin_write_pwm(LED_PIN, LED_HZ, (uint8_t)pct);
            (void)kode_pin_write_pwm(SERVO_PIN, SERVO_HZ, (uint8_t)(SERVO_MIN + (pct * SERVO_SPAN) / 100U));
        }

        bool now = !kode_pin_read(BUTTON_PIN);
        if ( now && !held )
        {
            presses++;
            (void)kode_widget_set_text(button, "Button: %u press%s", (unsigned)presses, (presses == 1U) ? "" : "es");
            kode_print("button pressed (%u)", (unsigned)presses);
        }
        held = now;

        /* The top button cycles the status LED: green, orange, blue, off. */
        if ( kode_button_was_pressed("top") )
        {
            static const uint8_t colours[][3] = { { 0, 200, 60 }, { 255, 90, 0 }, { 40, 90, 255 }, { 0, 0, 0 } };
            static unsigned which = 3U;

            which = (which + 1U) % 4U;
            (void)kode_led_set_rgb(colours[which][0], colours[which][1], colours[which][2]);
        }

        /* The bottom button buzzes the motor for a moment. */
        if ( kode_button_was_pressed("bottom") )
        {
            (void)kode_haptic_vibrate(true);
            kode_delay(BUZZ_MS);
            (void)kode_haptic_vibrate(false);
        }

        kode_delay(PERIOD_MS);
    }
}
