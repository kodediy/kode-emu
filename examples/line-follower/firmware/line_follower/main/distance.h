/* SPDX-License-Identifier: GPL-3.0-or-later */
/** @file distance.h @brief ST's VL53L1X laser distance sensor on the Robotics' I2C. */
#pragma once

#include <stdbool.h>
#include <stdint.h>

/** Nothing in its reach. */
#define DISTANCE_NONE 0xFFFFU

/** @brief Take the module's I2C and set the sensor measuring, 30 times a second. @return false when it does not answer. */
bool distance_begin(void);

/** @brief What is in front, in mm, as last measured; DISTANCE_NONE with nothing there. Returns at once. */
uint16_t distance_mm(void);
