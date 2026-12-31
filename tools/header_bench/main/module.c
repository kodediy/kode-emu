// SPDX-License-Identifier: GPL-3.0-or-later
// A module on the header, looked for the usual way and turned round: a
// camera (its frames), or else an SHT31 on its I2C and a knob on IO21.
#include <stdio.h>
#include "driver/gpio.h"
#include "driver/i2c_master.h"
#include "esp_adc/adc_oneshot.h"
#include "esp_cam_ctlr.h"
#include "esp_cam_ctlr_dvp.h"
#include "esp_heap_caps.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#define W 800
#define H 600

static volatile int frames;
static void *frame;

/* Turned round, contact n of the module is on contact 21 - n of the header. */
static int at(int io, int turned)
{
    static const int J3[14] = {8, 9, 10, 11, 12, 13, 14, 21, 19, 20, 17, 18, 15, 16};
    for (int i = 0; turned && i < 14; i++) {
        if (J3[i] == io) return J3[13 - i];
    }
    return io;
}

static bool wants(esp_cam_ctlr_handle_t h, esp_cam_ctlr_trans_t *t, void *arg)
{
    t->buffer = frame;
    t->buflen = W * H * 2;
    return false;
}

static bool done(esp_cam_ctlr_handle_t h, esp_cam_ctlr_trans_t *t, void *arg)
{
    frames++;
    return false;
}

static void camera(i2c_master_dev_handle_t d, int turned)
{
    /* 800 x 600, RGB565. */
    static const uint16_t set[][2] = {{0x3808, 3}, {0x3809, 0x20}, {0x380A, 2}, {0x380B, 0x58}, {0x4300, 0x6F}, {0x501F, 1}};
    for (int i = 0; i < 6; i++) i2c_master_transmit(d, (uint8_t[]){set[i][0] >> 8, set[i][0], set[i][1]}, 3, 100);
    static const int data[8] = {17, 15, 16, 18, 20, 21, 14, 13};
    esp_cam_ctlr_dvp_pin_config_t pins = {.data_width = CAM_CTLR_DATA_WIDTH_8, .vsync_io = at(10, turned), .de_io = at(12, turned), .pclk_io = at(19, turned), .xclk_io = -1};
    for (int i = 0; i < 16; i++) pins.data_io[i] = i < 8 ? at(data[i], turned) : -1;
    esp_cam_ctlr_dvp_config_t how = {.clk_src = CAM_CLK_SRC_DEFAULT, .h_res = W, .v_res = H, .cam_data_width = 8, .dma_burst_size = 128, .pin = &pins,
                                     .input_data_color_type = CAM_CTLR_COLOR_RGB565, .output_data_color_type = CAM_CTLR_COLOR_RGB565,
                                     .external_xtal = 1, .bk_buffer_dis = 1};
    esp_cam_ctlr_handle_t cam;
    ESP_ERROR_CHECK(esp_cam_new_dvp_ctlr(&how, &cam));
    if (!frame) frame = heap_caps_aligned_calloc(128, 1, W * H * 2, MALLOC_CAP_SPIRAM | MALLOC_CAP_DMA);
    esp_cam_ctlr_evt_cbs_t cbs = {.on_get_new_trans = wants, .on_trans_finished = done};
    ESP_ERROR_CHECK(esp_cam_ctlr_register_event_callbacks(cam, &cbs, NULL));
    ESP_ERROR_CHECK(esp_cam_ctlr_enable(cam));
    frames = 0;
    ESP_ERROR_CHECK(esp_cam_ctlr_start(cam));
    vTaskDelay(pdMS_TO_TICKS(1000));
    printf("camera %s: %d frames in a second\n", turned ? "turned round" : "as usual", frames);
    esp_cam_ctlr_stop(cam);
    esp_cam_ctlr_disable(cam);
    esp_cam_ctlr_del(cam);
}

static int knob(void)
{
    static adc_oneshot_unit_handle_t adc;
    adc_oneshot_unit_init_cfg_t unit = {.unit_id = ADC_UNIT_1};
    adc_oneshot_chan_cfg_t how = {.atten = ADC_ATTEN_DB_12, .bitwidth = ADC_BITWIDTH_DEFAULT};
    if (!adc) ESP_ERROR_CHECK(adc_oneshot_new_unit(&unit, &adc));
    adc_channel_t ch;
    adc_unit_t u;
    int raw = -1;
    adc_oneshot_io_to_channel(21, &u, &ch);
    adc_oneshot_config_channel(adc, ch, &how);
    adc_oneshot_read(adc, ch, &raw);
    return raw;
}

void module(int turned)
{
    i2c_master_bus_handle_t bus;
    i2c_master_dev_handle_t sensor;
    i2c_master_bus_config_t pins = {.i2c_port = 0, .scl_io_num = at(8, turned), .sda_io_num = at(9, turned), .clk_source = I2C_CLK_SRC_DEFAULT, .glitch_ignore_cnt = 7, .flags.enable_internal_pullup = 1};
    ESP_ERROR_CHECK(i2c_new_master_bus(&pins, &bus));
    i2c_device_config_t ov5640 = {.device_address = 0x3C, .scl_speed_hz = 100000};
    ESP_ERROR_CHECK(i2c_master_bus_add_device(bus, &ov5640, &sensor));
    uint8_t id[2] = {0};
    if (i2c_master_probe(bus, 0x3C, 50) == ESP_OK && i2c_master_transmit_receive(sensor, (uint8_t[]){0x30, 0x0A}, 2, id, 2, 100) == ESP_OK && id[0] == 0x56) {
        camera(sensor, turned);
    } else {
        printf("module %s: SHT31 %s, knob on IO21 %d\n", turned ? "turned round" : "as usual", i2c_master_probe(bus, 0x44, 50) == ESP_OK ? "there" : "not there", knob());
    }
    i2c_master_bus_rm_device(sensor);
    i2c_del_master_bus(bus);
    for (int io = 8; io < 22; io++) gpio_reset_pin(io);
}
