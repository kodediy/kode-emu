/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file distance.h
 * @brief ST's VL53L1X laser distance sensor on the Robotics' I2C.
 */
#ifndef DISTANCE_H_
#define DISTANCE_H_

#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ---- What it measures ---- */

#define DISTANCE_NONE  0xFFFFU   /**< Nothing in its reach. */

/* ---- Calls: they wait for the bus, so they are for the worker ---- */

/**
 * @brief Take the module's I2C and set the sensor measuring, 30 times a second.
 *
 * Called again when the module has left and is back, it starts afresh.
 * @return true; false when it does not answer.
 */
bool distance_begin(void);

/**
 * @brief What is in front. It asks the sensor and never waits for a measurement.
 * @return Millimetres, as last measured; DISTANCE_NONE with nothing there.
 */
uint16_t distance_mm(void);

#ifdef __cplusplus
}
#endif

#endif /* DISTANCE_H_ */
