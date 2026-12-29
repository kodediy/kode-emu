/* SPDX-License-Identifier: GPL-3.0-or-later */
/**
 * @file distance.c
 * @brief The least of a VL53L1X's driver: start it, and read what it measured.
 *
 * The table of settings and the order things go in are those of ST's own
 * "Ultra Lite Driver": Copyright (c) 2018 STMicroelectronics, BSD-3-Clause.
 */
#include "distance.h"

#include "driver/i2c_master.h"

#include "kode.h"
#include "robotics.h"

#define ADDRESS         0x29
#define SPEED_HZ        400000U
#define WAIT_MS         20

#define VHV_LOOP_BOUND  0x0008U
#define VHV_INIT        0x000BU
#define SETTINGS        0x002DU  /**< The table's first register. */
#define DATA_READY      0x0031U
#define PERIOD          0x006CU
#define CLEAR           0x0086U
#define START           0x0087U
#define RANGE_STATUS    0x0089U
#define RANGE_MM        0x0096U
#define OSCILLATOR      0x00DEU
#define BOOTED          0x00E5U
#define MODEL           0x010FU

#define MODEL_ID        0xEACCU
#define PERIOD_MS       33U
#define STATUS_GOOD     9U
#define ASK_MS          2U       /**< in_time() asks this often...  */
#define ASKS_MAX        170U     /**< ...and this many times at most. */

static const uint8_t s_settings[] = {
    0x00, 0x00, 0x00, 0x01, 0x02, 0x00, 0x02, 0x08, 0x00, 0x08, 0x10, 0x01, 0x01,
    0x00, 0x00, 0x00, 0x00, 0xff, 0x00, 0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
    0x0b, 0x00, 0x00, 0x02, 0x0a, 0x21, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00,
    0xc8, 0x00, 0x00, 0x38, 0xff, 0x01, 0x00, 0x08, 0x00, 0x00, 0x01, 0xcc, 0x0f,
    0x01, 0xf1, 0x0d, 0x01, 0x68, 0x00, 0x80, 0x08, 0xb8, 0x00, 0x00, 0x00, 0x00,
    0x0f, 0x89, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x0f, 0x0d, 0x0e,
    0x0e, 0x00, 0x00, 0x02, 0xc7, 0xff, 0x9b, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
};

static i2c_master_bus_handle_t s_bus;                 /**< The module's pair, as the app's bus.  */
static i2c_master_dev_handle_t s_dev;                 /**< The sensor on it; NULL until started. */
static uint16_t                s_mm = DISTANCE_NONE;  /**< The last measurement.                 */

/** @brief Let the bus go, of a module that has left. */
static void drop_bus(void)
{
    if ( NULL != s_dev )
    {
        (void)i2c_master_bus_rm_device(s_dev);
        s_dev = NULL;
    }
    if ( NULL != s_bus )
    {
        (void)i2c_del_master_bus(s_bus);
        s_bus = NULL;
        (void)robotics_i2c_return();
    }
    s_mm = DISTANCE_NONE;
}

static bool put(uint16_t reg, const uint8_t *data, size_t n)
{
    uint8_t head[2] = { (uint8_t)(reg >> 8), (uint8_t)reg };
    i2c_master_transmit_multi_buffer_info_t parts[2] = {
        { .write_buffer = head, .buffer_size = sizeof head },
        { .write_buffer = (uint8_t *)data, .buffer_size = n },
    };
    return i2c_master_multi_buffer_transmit(s_dev, parts, 2, WAIT_MS) == ESP_OK;
}

static bool put8(uint16_t reg, uint8_t v)
{
    return put(reg, &v, 1U);
}

static bool get(uint16_t reg, uint8_t *data, size_t n)
{
    uint8_t head[2] = { (uint8_t)(reg >> 8), (uint8_t)reg };
    return i2c_master_transmit_receive(s_dev, head, sizeof head, data, n, WAIT_MS) == ESP_OK;
}

/** @brief Its flag, low when a measurement waits (the table's setting). */
static bool ready(void)
{
    uint8_t v = 1U;
    return get(DATA_READY, &v, 1U) && ((v & 1U) != 0U);
}

/** @brief @p what, asked every 2 ms for up to a third of a second. */
static bool in_time(bool (*what)(void))
{
    for ( uint32_t i = 0U; ASKS_MAX > i; i++ )
    {
        if ( what() )
        {
            return true;
        }
        kode_delay(ASK_MS);
    }
    return false;
}

static bool booted(void)
{
    uint8_t v = 0U;
    return get(BOOTED, &v, 1U) && (0U != v);
}

bool distance_begin(void)
{
    uint8_t scl, sda, two[2];
    robotics_status_t st;

    drop_bus();
    if ( !robotics_i2c_lend(&scl, &sda) || !robotics_status(&st) )
    {
        return false;
    }
    const i2c_master_bus_config_t bus_cfg = {
        .i2c_port = (i2c_port_num_t)st.i2c_port,
        .scl_io_num = scl,
        .sda_io_num = sda,
        .clk_source = I2C_CLK_SRC_DEFAULT,
        .glitch_ignore_cnt = 7,
    };
    const i2c_device_config_t dev_cfg = {
        .dev_addr_length = I2C_ADDR_BIT_LEN_7,
        .device_address = ADDRESS,
        .scl_speed_hz = SPEED_HZ,
    };
    if ( (i2c_new_master_bus(&bus_cfg, &s_bus) != ESP_OK)
      || (i2c_master_bus_add_device(s_bus, &dev_cfg, &s_dev) != ESP_OK)
      || !in_time(booted)
      || !get(MODEL, two, 2U) || ((((uint32_t)two[0] << 8) | two[1]) != MODEL_ID)
      || !put(SETTINGS, s_settings, sizeof s_settings) )
    {
        return false;
    }
    /* One measurement for nothing: it sets itself for the temperature. */
    if ( !put8(START, 0x40U) || !in_time(ready) || !put8(CLEAR, 1U) || !put8(START, 0U)
      || !put8(VHV_LOOP_BOUND, 0x09U) || !put8(VHV_INIT, 0U) || !get(OSCILLATOR, two, 2U) )
    {
        return false;
    }
    /* Its period counts its own clock's ticks, 7.5 % slow. */
    uint32_t p = ((((uint32_t)two[0] << 8) | two[1]) & 0x3FFU) * PERIOD_MS * 1075U / 1000U;
    const uint8_t four[4] = { (uint8_t)(p >> 24), (uint8_t)(p >> 16), (uint8_t)(p >> 8), (uint8_t)p };
    return put(PERIOD, four, sizeof four) && put8(START, 0x40U);
}

uint16_t distance_mm(void)
{
    uint8_t v[2], status;

    if ( (NULL != s_dev) && ready() )
    {
        if ( get(RANGE_STATUS, &status, 1U) && get(RANGE_MM, v, 2U) )
        {
            s_mm = DISTANCE_NONE;
            if ( STATUS_GOOD == (status & 0x1FU) )
            {
                s_mm = (uint16_t)(((uint16_t)v[0] << 8) | v[1]);
            }
        }
        (void)put8(CLEAR, 1U);
    }
    return s_mm;
}
