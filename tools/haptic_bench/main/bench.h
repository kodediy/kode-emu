/* SPDX-License-Identifier: MIT */
#pragma once
#include <stddef.h>
#include <stdint.h>
#include "driver/i2c_master.h"

void put(i2c_master_dev_handle_t d, uint8_t r, const uint8_t *v, size_t n);
void w(i2c_master_dev_handle_t d, uint8_t r, uint8_t v);
uint8_t r1(i2c_master_dev_handle_t d, uint8_t r);
void ms(int n);

int draw(int8_t *wave, float hz, float on, float stop);

/* The built-in vibrations, as kode-sdk plays them and made of hits that stop, in turns, for a hand. */
void feel(i2c_master_bus_handle_t bus, i2c_master_dev_handle_t aw);

/* The accelerometer's 128 samples from now on (it says when that was), and what they were. */
int64_t imu_start(void);
void imu_tell(void);

/* Single hits with a stop, to see how short they get. */
void hits(i2c_master_dev_handle_t aw);
/* And kode-sdk's six built-in vibrations, whole, with the brake and without. */
void six(i2c_master_dev_handle_t aw);
