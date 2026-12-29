/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file line_follower_main.c
 * @brief A robot that follows a line and carries a pot from one mark to the next.
 *
 * The top button sets it going, and stops it. At a mark across the line it
 * lifts the pot, if the laser saw one in front; at the next it leaves it
 * there, backs away and waits for the button. Anything in its way stops it.
 *
 * Wires, on the Robotics module: the left motor on MOTOR A and the right one
 * on MOTOR B, so that a positive power goes forward; the lift's servo on J402;
 * the line sensor's OUT1 (left), OUT2 and OUT3 on GPIO16, 17 and 18; the
 * VL53L1X on SDA and SCL.
 *
 * The 5 V are the battery's, 1 A at most for all: the motors never change
 * speed at once (RAMP_MS), and they stand still while the servo moves.
 */
#include <math.h>
#include <stdbool.h>
#include <stdint.h>

#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#include "kode.h"
#include "robotics.h"

#include "distance.h"

#define TICK_MS        10U     /**< It looks at the line and steers a hundred times a second. */
#define WATCHDOG_MS    1000U   /**< Nothing asked for this long: the module stops all.        */

/* ---- Driving, in % of the motors ---- */
#define CRUISE         55.0f
#define SLOW           30.0f   /**< Near the pot.                                              */
#define RAMP_MS        60U     /**< From still to full: with more, it steers too late.         */
#define STEER          6.0f    /**< For each mm that the line is off to a side.                */
#define STEER_RATE     0.30f   /**< For each mm a second that it goes off.                     */

/* ---- The line ---- */
#define EYE_MM         8.0f    /**< From one eye to the next.                                  */
#define DARK           0.75f   /**< Both outer eyes over this: a mark.                         */
#define LOST           0.35f   /**< All three under this between them: no line.                */
#define LOST_MS        600U    /**< Without it for this long, it gives up.                     */

/* ---- The pot ---- */
#define FORK_DOWN      45U     /**< The servo's angles.                                        */
#define FORK_UP        80U
#define FORK_SPEED     40U     /**< Degrees a second.                                          */
#define POT_NEAR_MM    130U    /**< The laser sees it: slow down.                              */
#define PUSH_MS        100U    /**< From the mark until the pot is right in the fork.          */
#define AWAY_MS        900U    /**< Backwards, out of the pot it left.                         */
#define BLOCKED_MM     90U     /**< Carrying, something this near stops it.                    */

KODE_APP_MANIFEST("Line follower", "example");

/** Why driving ended. */
typedef enum { MARK, BUTTON, NO_LINE, NO_MODULE } end_t;

static uint8_t s_eye[3];                 /**< The eyes' pins, left to right.                   */
static float s_white[3] = { 1200.0f, 1200.0f, 1200.0f }; /**< Each eye's least and most, mV.   */
static float s_black[3] = { 2000.0f, 2000.0f, 2000.0f };
static bool s_mark;                      /**< Both outer eyes see black.                       */
static float s_off;                      /**< Where the line is, mm to the left.               */
static bool s_laser;
static kode_widget_t s_say;

static void say(const char *text)
{
    kode_print("%s", text);
    (void)kode_widget_set_text(s_say, "%s", text);
}

/** @brief Look down. @return false with no line in sight; s_off stays then on the side it went. */
static bool look(void)
{
    float dark[3], sum = 0.0f;

    for ( int i = 0; i < 3; i++ )
    {
        float mv = (float)kode_pin_read_analog(s_eye[i]);
        s_white[i] = fminf(s_white[i], mv);
        s_black[i] = fmaxf(s_black[i], mv);
        dark[i] = (mv - s_white[i]) / (s_black[i] - s_white[i]);
        sum += dark[i];
    }
    s_mark = (dark[0] > DARK) && (dark[2] > DARK);
    if ( sum < LOST )
    {
        s_off = copysignf(1.5f * EYE_MM, s_off);
        return false;
    }
    s_off = EYE_MM * (dark[0] - dark[2]) / sum;
    return true;
}

static void drive(float left, float right)
{
    (void)robotics_motor_drive(ROBOTICS_MOTOR_A, (int8_t)lroundf(fmaxf(-100.0f, fminf(100.0f, left))));
    (void)robotics_motor_drive(ROBOTICS_MOTOR_B, (int8_t)lroundf(fmaxf(-100.0f, fminf(100.0f, right))));
}

static void stand(void)
{
    (void)robotics_motor_brake(ROBOTICS_MOTOR_A);
    (void)robotics_motor_brake(ROBOTICS_MOTOR_B);
}

/** @brief Wait, telling the watchdog that the app is alive. */
static void rest(uint32_t ms)
{
    for ( ; ms > 0U; ms -= (ms < 100U) ? ms : 100U )
    {
        (void)robotics_watchdog_set(WATCHDOG_MS);
        kode_delay((ms < 100U) ? ms : 100U);
    }
}

/**
 * @brief Along the line until a mark, after @p blind ms without looking for one.
 * @param pot Set when the mark was reached with something right in front; NULL when carrying.
 */
static end_t follow(uint32_t blind, bool *pot)
{
    TickType_t wake = xTaskGetTickCount();
    uint32_t gone = 0U, lost = 0U;
    float before = 0.0f;
    bool near = false, waiting = false;

    for ( ;; )
    {
        if ( kode_button_was_pressed("top") )
        {
            return BUTTON;
        }
        if ( !robotics_is_present() )
        {
            return NO_MODULE;
        }
        lost = look() ? 0U : lost + TICK_MS;
        if ( lost > LOST_MS )
        {
            return NO_LINE;
        }
        uint16_t mm = distance_mm();
        near = near || ((pot != NULL) && (mm < POT_NEAR_MM));
        if ( s_mark && (gone >= blind) )
        {
            if ( pot != NULL )
            {
                *pot = near;
            }
            return MARK;
        }
        bool blocked = (pot == NULL) && (mm < BLOCKED_MM);
        if ( blocked != waiting )
        {
            waiting = blocked;
            say(blocked ? "Something is in the way" : "On my way");
        }
        if ( blocked )
        {
            stand();
            (void)robotics_watchdog_set(WATCHDOG_MS);
        }
        else
        {
            /* Over a mark the line is on both sides: straight on. */
            float off = s_mark ? 0.0f : s_off;
            float speed = near ? SLOW : CRUISE;
            float turn = (STEER * off + STEER_RATE * (off - before) * 1000.0f / (float)TICK_MS) * speed / CRUISE;
            before = off;
            /* The inner wheel stands still at most: the other way, the SDK would brake it first. */
            drive(fmaxf(0.0f, speed - turn), fmaxf(0.0f, speed + turn));
            gone += TICK_MS;
        }
        vTaskDelayUntil(&wake, pdMS_TO_TICKS(TICK_MS));
    }
}

static void fork_to(uint8_t deg)
{
    robotics_status_t st;

    (void)robotics_servo_angle(ROBOTICS_SERVO_1, deg);
    do
    {
        rest(50U);
    } while ( robotics_status(&st) && st.present && st.servo_moving );
    rest(250U);
}

/** @brief One errand: the pot at the first mark that has one, left at the next. */
static end_t carry(void)
{
    uint32_t blind = 0U;

    say("Looking for the pot");
    for ( ;; )
    {
        bool pot = false;
        end_t end = follow(blind, &pot);
        if ( end != MARK )
        {
            return end;
        }
        if ( pot )
        {
            break;
        }
        blind = 500U;
    }
    drive(SLOW, SLOW);
    rest(PUSH_MS);
    stand();
    rest(300U);
    say("Up it goes");
    fork_to(FORK_UP);
    say("Carrying it");
    end_t end = follow(700U, NULL);
    if ( end != MARK )
    {
        return end;
    }
    stand();
    rest(400U);
    say("Here it stays");
    fork_to(FORK_DOWN);
    drive(-SLOW, -SLOW);
    rest(AWAY_MS);
    return MARK;
}

void app_main(void)
{
    kode_init();
    kode_screen_new("Line follower");
    s_say = kode_screen_add_text("Hello");

    /* On the battery J3 has no 5 V until they are asked for. With USB in this
     * is refused, and the cable feeds the motors. */
    (void)kode_pin_power_5v(true);
    (void)robotics_begin();
    while ( !robotics_wait_present(5000U) )
    {
        say("Plug the Robotics module in");
    }
    (void)robotics_motor_set_ramp(RAMP_MS);
    (void)robotics_servo_set_speed(ROBOTICS_SERVO_1, FORK_SPEED);
    s_eye[0] = robotics_header_position(ROBOTICS_BSP_POSITION_J404_3);
    s_eye[1] = robotics_header_position(ROBOTICS_BSP_POSITION_J404_4);
    s_eye[2] = robotics_header_position(ROBOTICS_BSP_POSITION_J404_5);
    s_laser = distance_begin();
    (void)robotics_servo_angle(ROBOTICS_SERVO_1, FORK_DOWN);
    say(s_laser ? "Press the top button" : "The laser does not answer");

    for ( ;; )
    {
        if ( kode_button_was_pressed("top") )
        {
            end_t end = carry();
            stand();
            say((end == MARK) ? "Done. Top button: again"
                : (end == BUTTON) ? "Stopped. Top button: go on"
                : (end == NO_LINE) ? "Where is the line?" : "The Robotics module is gone");
        }
        rest(20U);
    }
}
