/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file line.c
 * @brief The three eyes that look at the floor, on the Robotics' GPIO16, 17 and 18.
 */
#include "line.h"

#include <math.h>
#include <stdint.h>

#include "robotics_sys.h"

#define EYES       3U        /**< How many there are, left to right.               */
#define LEFT       0U        /**< The left eye.                                    */
#define RIGHT      2U        /**< The right eye.                                   */
#define EYE_MM     8.0f      /**< From one eye to the next.                        */
#define PAST_MM    12.0f     /**< Where the line is taken to be once out of sight. */
#define DARK       0.75f     /**< Both outer eyes over this: a mark.               */
#define LOST       0.35f     /**< All three under this between them: no line.      */
#define WHITE_MV   1200.0f   /**< An eye's white until it has seen a whiter one.   */
#define BLACK_MV   2000.0f   /**< And its black until it has seen a blacker one.   */

static uint8_t s_pin[EYES];                                   /**< Their pins.                  */
static float   s_white[EYES] = { WHITE_MV, WHITE_MV, WHITE_MV };   /**< The least each has read, mV. */
static float   s_black[EYES] = { BLACK_MV, BLACK_MV, BLACK_MV };   /**< And the most.                */

void line_begin(void)
{
    s_pin[0] = robotics_sys_header_position(ROBOTICS_BSP_POSITION_J404_3);
    s_pin[1] = robotics_sys_header_position(ROBOTICS_BSP_POSITION_J404_4);
    s_pin[2] = robotics_sys_header_position(ROBOTICS_BSP_POSITION_J404_5);
}

/**
 * @brief How dark it is under one eye.
 * @param i The eye.
 * @return From 0, the whitest it has seen, to 1, the blackest.
 */
static float line_dark(uint32_t i)
{
    uint16_t raw        = 0U;
    int32_t  mv         = 0;
    bool     calibrated = false;
    float    level      = 0.0f;

    if ( (KODE_OK == kode_sys_exp_adc(s_pin[i], &raw, &mv, &calibrated)) && (0 < mv) )
    {
        level = (float)mv;
    }
    s_white[i] = fminf(s_white[i], level);
    s_black[i] = fmaxf(s_black[i], level);
    return (level - s_white[i]) / (s_black[i] - s_white[i]);
}

void line_look(line_t *line)
{
    float dark[EYES];
    float sum = 0.0f;

    for ( uint32_t i = 0U; EYES > i; i++ )
    {
        dark[i] = line_dark(i);
        sum += dark[i];
    }
    line->mark = (DARK < dark[LEFT]) && (DARK < dark[RIGHT]);
    line->seen = (LOST <= sum);
    if ( line->seen )
    {
        line->off_mm = EYE_MM * (dark[LEFT] - dark[RIGHT]) / sum;
    }
    else
    {
        line->off_mm = copysignf(PAST_MM, line->off_mm);
    }
}
