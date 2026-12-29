/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file servo_arm_main.c
 * @brief An arm of two micro servos: the top button makes it write KODE in the air and knock a tower down.
 *
 * The shoulder's servo is on IO12 and the elbow's on IO13. The app only knows
 * the arm's lengths: it works out both angles and sends the pulses.
 *
 * The pulses come from the MCPWM and not from kode_pin_write_pwm(), whose duty
 * is a whole percent: at 50 Hz that is 200 us, 18 degrees of a servo.
 */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>

#include "driver/mcpwm_prelude.h"
#include "esp_err.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#include "kode.h"

/* ---- The servos ---- */
#define SHOULDER_PIN   12        /**< The shoulder's signal.                       */
#define ELBOW_PIN      13        /**< The elbow's signal.                          */
#define FRAME_MS       20U       /**< A hobby servo's frame: 50 Hz.                */
#define TICK_HZ        1000000U  /**< The MCPWM counts microseconds.               */
#define PULSE_MID_US   1500.0f   /**< The pulse at 0 degrees, the arm straight up. */
#define PULSE_SPAN_US  500.0f    /**< From the middle to 90 degrees, either way.   */

/* ---- The arm, in mm ---- */
#define LINK_MM        60.0f     /**< Shoulder to elbow, and elbow to tip.         */
#define SHOULDER_X     (-5.4f)   /**< The shoulder's axis.                         */
#define SHOULDER_Z     36.3f     /**< Its height over the table.                   */
#define PI_F           3.14159265f

/* ---- What it writes ---- */
#define LETTER_PITCH   19.0f     /**< From one letter to the next, mm.             */
#define PEN_SPEED      75.0f     /**< Writing, mm/s.                               */
#define MOVE_SPEED     150.0f    /**< Between letters, mm/s.                       */
#define SCALE          4.3f      /**< Pixels of the canvas per mm.                 */
#define CANVAS_W       330U
#define CANVAS_H       120U

KODE_APP_MANIFEST("Servo arm", "example");

static mcpwm_cmpr_handle_t s_shoulder;
static mcpwm_cmpr_handle_t s_elbow;
static kode_canvas_t s_canvas;
static TickType_t s_wake;        /**< When the last frame began.                   */
static uint32_t s_ms;            /**< The path's own time.                         */
static float s_x = SHOULDER_X;   /**< Where the tip is asked to be, mm.            */
static float s_z = SHOULDER_Z + 112.0f;

/** @brief A comparator whose pulse comes out of @p gpio, on operator @p oper. */
static mcpwm_cmpr_handle_t servo_new(mcpwm_oper_handle_t oper, int gpio)
{
    mcpwm_cmpr_handle_t cmpr = NULL;
    mcpwm_gen_handle_t gen = NULL;
    const mcpwm_comparator_config_t cmpr_cfg = { .flags.update_cmp_on_tez = true };
    const mcpwm_generator_config_t gen_cfg = { .gen_gpio_num = gpio };

    ESP_ERROR_CHECK(mcpwm_new_comparator(oper, &cmpr_cfg, &cmpr));
    ESP_ERROR_CHECK(mcpwm_new_generator(oper, &gen_cfg, &gen));
    ESP_ERROR_CHECK(mcpwm_comparator_set_compare_value(cmpr, (uint32_t)PULSE_MID_US));
    ESP_ERROR_CHECK(mcpwm_generator_set_action_on_timer_event(gen,
        MCPWM_GEN_TIMER_EVENT_ACTION(MCPWM_TIMER_DIRECTION_UP, MCPWM_TIMER_EVENT_EMPTY, MCPWM_GEN_ACTION_HIGH)));
    ESP_ERROR_CHECK(mcpwm_generator_set_action_on_compare_event(gen,
        MCPWM_GEN_COMPARE_EVENT_ACTION(MCPWM_TIMER_DIRECTION_UP, cmpr, MCPWM_GEN_ACTION_LOW)));
    return cmpr;
}

static void servos_start(void)
{
    mcpwm_timer_handle_t timer = NULL;
    mcpwm_oper_handle_t oper = NULL;
    const mcpwm_timer_config_t timer_cfg = {
        .group_id      = 0,
        .clk_src       = MCPWM_TIMER_CLK_SRC_DEFAULT,
        .resolution_hz = TICK_HZ,
        .count_mode    = MCPWM_TIMER_COUNT_MODE_UP,
        .period_ticks  = FRAME_MS * (TICK_HZ / 1000U),
    };
    const mcpwm_operator_config_t oper_cfg = { .group_id = 0 };

    ESP_ERROR_CHECK(mcpwm_new_timer(&timer_cfg, &timer));
    ESP_ERROR_CHECK(mcpwm_new_operator(&oper_cfg, &oper));
    ESP_ERROR_CHECK(mcpwm_operator_connect_timer(oper, timer));
    s_shoulder = servo_new(oper, SHOULDER_PIN);
    s_elbow = servo_new(oper, ELBOW_PIN);
    ESP_ERROR_CHECK(mcpwm_timer_enable(timer));
    ESP_ERROR_CHECK(mcpwm_timer_start_stop(timer, MCPWM_TIMER_START_NO_STOP));
}

/** @brief Turn a servo to @p rad, from -90 to 90 degrees. */
static void servo_write(mcpwm_cmpr_handle_t servo, float rad)
{
    float us = PULSE_MID_US + PULSE_SPAN_US * fmaxf(-1.0f, fminf(1.0f, rad / (PI_F / 2.0f)));
    ESP_ERROR_CHECK(mcpwm_comparator_set_compare_value(servo, (uint32_t)lroundf(us)));
}

/** @brief Take the tip to (@p x, @p z): both angles, from the triangle the two links make. */
static void arm_write(float x, float z)
{
    float left = SHOULDER_X - x;
    float up = z - SHOULDER_Z;
    float elbow = 2.0f * acosf(fminf(1.0f, hypotf(left, up) / (2.0f * LINK_MM)));

    servo_write(s_elbow, elbow);
    servo_write(s_shoulder, atan2f(left, up) - elbow / 2.0f);
}

/** @brief One millisecond of the path; every frame, the servos and, writing, the screen. */
static void step(float x, float z, bool pen)
{
    if ( (++s_ms % FRAME_MS) != 0U )
    {
        return;
    }
    arm_write(x, z);
    if ( pen )
    {
        /* The arm leans to its left, which is -x: the same way up as the glass. */
        int32_t px = (int32_t)lroundf((x - (SHOULDER_X - 37.5f)) * SCALE);
        int32_t py = (int32_t)lroundf((SHOULDER_Z + 112.0f - z) * SCALE);
        (void)kode_fill_circle(s_canvas, px, py, 4, KODE_YELLOW);
    }
    vTaskDelayUntil(&s_wake, pdMS_TO_TICKS(FRAME_MS));
}

static void hold(uint32_t ms)
{
    while ( ms-- > 0U )
    {
        step(s_x, s_z, false);
    }
}

/** @brief A straight line to (@p x, @p z) at @p speed, in mm/s. */
static void go(float x, float z, float speed, bool pen)
{
    float x0 = s_x;
    float z0 = s_z;
    uint32_t n = (uint32_t)fmaxf(1.0f, roundf(hypotf(x - x0, z - z0) / speed * 1000.0f));

    for ( uint32_t k = 1U; k <= n; k++ )
    {
        float f = (float)k / (float)n;
        step(x0 + (x - x0) * f, z0 + (z - z0) * f, pen);
    }
    s_x = x;
    s_z = z;
}

/** @brief Write to a point of letter @p i, in its box of 14 by 22 mm. */
static void letter(int i, float x, float z, bool pen)
{
    go(SHOULDER_X - 35.5f + LETTER_PITCH * (float)i + x, SHOULDER_Z + 87.5f + z,
       pen ? PEN_SPEED : MOVE_SPEED, pen);
}

/** @brief Letter @p i's first point: there with the pen up, and wait for the arm. */
static void letter_start(int i, float x, float z)
{
    hold(80U);
    letter(i, x, z, false);
    hold(120U);
}

static void write_kode(void)
{
    letter_start(0, 0.0f, 0.0f);
    letter(0, 0.0f, 22.0f, true);
    letter(0, 0.0f, 9.0f, true);
    letter(0, 13.0f, 22.0f, true);
    letter(0, 4.0f, 13.0f, true);
    letter(0, 13.0f, 0.0f, true);

    letter_start(1, 7.0f, 22.0f);
    for ( int k = 1; k <= 40; k++ )
    {
        float t = 2.0f * PI_F * (float)k / 40.0f;
        letter(1, 7.0f - 7.0f * sinf(t), 11.0f + 11.0f * cosf(t), true);
    }

    letter_start(2, 0.0f, 0.0f);
    letter(2, 0.0f, 22.0f, true);
    letter(2, 5.0f, 22.0f, true);
    for ( int k = 1; k <= 24; k++ )
    {
        float t = PI_F * (float)k / 24.0f;
        letter(2, 5.0f + 9.0f * sinf(t), 11.0f + 11.0f * cosf(t), true);
    }
    letter(2, 0.0f, 0.0f, true);

    letter_start(3, 13.0f, 22.0f);
    letter(3, 0.0f, 22.0f, true);
    letter(3, 0.0f, 11.0f, true);
    letter(3, 10.0f, 11.0f, true);
    letter(3, 0.0f, 11.0f, true);
    letter(3, 0.0f, 0.0f, true);
    letter(3, 13.0f, 0.0f, true);
}

/** @brief Down along an arc inside the tower, then outwards through it. */
static void knock_down(void)
{
    const float r = 88.0f;
    float from = atan2f(SHOULDER_X - s_x, s_z - SHOULDER_Z);
    float to = 99.0f * PI_F / 180.0f;

    for ( int k = 0; k <= 60; k++ )
    {
        float a = from + (to - from) * (float)k / 60.0f;
        go(SHOULDER_X - r * sinf(a), SHOULDER_Z + r * cosf(a), 170.0f, false);
    }
    hold(400U);
    go(SHOULDER_X - 117.0f, SHOULDER_Z - 12.0f, 260.0f, false);
    hold(1000U);
}

void app_main(void)
{
    kode_init();

    kode_screen_new("Servo arm");
    s_canvas = kode_screen_add_canvas(CANVAS_W, CANVAS_H);
    kode_widget_t say = kode_screen_add_text("Press the top button");

    /* The servos' 5 V: on the battery, J3 has none until it is asked for. With
     * USB in it is refused, and the cable feeds them. */
    (void)kode_pin_power_5v(true);
    servos_start();
    arm_write(s_x, s_z);
    kode_print("arm ready");

    for ( ;; )
    {
        if ( kode_button_was_pressed("top") )
        {
            (void)kode_canvas_fill(s_canvas, KODE_BLACK);
            s_wake = xTaskGetTickCount();
            s_ms = 0U;
            kode_print("writing");
            (void)kode_widget_set_text(say, "Writing");
            write_kode();
            hold(500U);
            kode_print("knocking the tower down");
            (void)kode_widget_set_text(say, "Mind the tower");
            knock_down();
            kode_print("done");
            (void)kode_widget_set_text(say, "Done. Top button: again");
        }
        kode_delay(FRAME_MS);
    }
}
