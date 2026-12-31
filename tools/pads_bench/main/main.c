/*
 * What the ESP32-P4 does between its peripherals and its pads, for something
 * plugged in to them: PWM right and turned over, a pad on hold over a restart,
 * and sigma-delta. Each step stays half a second.
 */
#include <stdio.h>

#include "driver/dedic_gpio.h"
#include "driver/gpio.h"
#include "driver/ledc.h"
#include "driver/mcpwm_prelude.h"
#include "driver/sdm.h"
#include "esp_attr.h"
#include "esp_rom_gpio.h"
#include "esp_system.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "soc/gpio_sig_map.h"

enum { PAD = 8, OTHER = 9 };

static void step(const char *what)
{
    printf("STEP %s\n", what);
    fflush(stdout);
    vTaskDelay(pdMS_TO_TICKS(500));
}

static void pwm(int duty, bool turned)
{
    ledc_timer_config_t t = {.speed_mode = LEDC_LOW_SPEED_MODE, .duty_resolution = LEDC_TIMER_10_BIT, .timer_num = 0, .freq_hz = 1000, .clk_cfg = LEDC_AUTO_CLK};
    ESP_ERROR_CHECK(ledc_timer_config(&t));
    ledc_channel_config_t c = {.gpio_num = PAD, .speed_mode = LEDC_LOW_SPEED_MODE, .channel = 0, .timer_sel = 0, .duty = duty, .flags.output_invert = turned};
    ESP_ERROR_CHECK(ledc_channel_config(&c));
}

static void mcpwm(bool turned)
{
    static mcpwm_oper_handle_t o;
    static mcpwm_cmpr_handle_t c;
    static mcpwm_gen_handle_t g;
    if (g) {
        ESP_ERROR_CHECK(mcpwm_del_generator(g));
    } else {
        mcpwm_timer_handle_t t;
        mcpwm_timer_config_t tc = {.clk_src = MCPWM_TIMER_CLK_SRC_DEFAULT, .resolution_hz = 1000000, .count_mode = MCPWM_TIMER_COUNT_MODE_UP, .period_ticks = 1000};
        ESP_ERROR_CHECK(mcpwm_new_timer(&tc, &t));
        mcpwm_operator_config_t oc = {0};
        ESP_ERROR_CHECK(mcpwm_new_operator(&oc, &o));
        ESP_ERROR_CHECK(mcpwm_operator_connect_timer(o, t));
        mcpwm_comparator_config_t cc = {.flags.update_cmp_on_tez = true};
        ESP_ERROR_CHECK(mcpwm_new_comparator(o, &cc, &c));
        ESP_ERROR_CHECK(mcpwm_comparator_set_compare_value(c, 250));
        ESP_ERROR_CHECK(mcpwm_timer_enable(t));
        ESP_ERROR_CHECK(mcpwm_timer_start_stop(t, MCPWM_TIMER_START_NO_STOP));
    }
    mcpwm_generator_config_t gc = {.gen_gpio_num = PAD, .flags.invert_pwm = turned};
    ESP_ERROR_CHECK(mcpwm_new_generator(o, &gc, &g));
    ESP_ERROR_CHECK(mcpwm_generator_set_action_on_timer_event(g, MCPWM_GEN_TIMER_EVENT_ACTION(MCPWM_TIMER_DIRECTION_UP, MCPWM_TIMER_EVENT_EMPTY, MCPWM_GEN_ACTION_HIGH)));
    ESP_ERROR_CHECK(mcpwm_generator_set_action_on_compare_event(g, MCPWM_GEN_COMPARE_EVENT_ACTION(MCPWM_TIMER_DIRECTION_UP, c, MCPWM_GEN_ACTION_LOW)));
}

void app_main(void)
{
    if (esp_reset_reason() == ESP_RST_SW) {
        step("restarted: GPIO9 is still high");
        gpio_set_direction(OTHER, GPIO_MODE_OUTPUT);
        gpio_set_level(OTHER, 0);
        step("set low: still high");
        gpio_hold_dis(OTHER);
        step("let go: low");
        printf("DONE\n");
        return;
    }
    pwm(256, false);
    step("a quarter");
    pwm(256, true);
    step("turned over, three quarters");
    ledc_set_duty(LEDC_LOW_SPEED_MODE, 0, 0);
    ledc_update_duty(LEDC_LOW_SPEED_MODE, 0);
    step("none, turned over: high");
    ledc_stop(LEDC_LOW_SPEED_MODE, 0, 0);
    gpio_reset_pin(PAD);
    gpio_set_direction(PAD, GPIO_MODE_OUTPUT);
    gpio_set_level(PAD, 0);
    step("plain, low");
    esp_rom_gpio_connect_out_signal(PAD, SIG_GPIO_OUT_IDX, true, false);
    step("plain, low, turned over: high");
    gpio_set_level(PAD, 1);
    step("plain, high, turned over: low");
    mcpwm(false);
    step("MCPWM, a quarter");
    mcpwm(true);
    step("MCPWM, turned over, three quarters");
    gpio_reset_pin(PAD);
    sdm_channel_handle_t s;
    sdm_config_t sc = {.clk_src = SDM_CLK_SRC_DEFAULT, .sample_rate_hz = 1000000, .gpio_num = PAD};
    ESP_ERROR_CHECK(sdm_new_channel(&sc, &s));
    ESP_ERROR_CHECK(sdm_channel_enable(s));
    step("sigma-delta, half");
    sdm_channel_set_pulse_density(s, -64);
    step("sigma-delta, a quarter");
    dedic_gpio_bundle_handle_t b;
    const int pads[] = {OTHER};
    dedic_gpio_bundle_config_t bc = {.gpio_array = pads, .array_size = 1, .flags = {.out_en = 1}};
    ESP_ERROR_CHECK(dedic_gpio_new_bundle(&bc, &b));
    dedic_gpio_bundle_write(b, 1, 1);
    step("GPIO9 high by the core");
    dedic_gpio_del_bundle(b);
    gpio_set_direction(OTHER, GPIO_MODE_OUTPUT);
    gpio_set_level(OTHER, 1);
    gpio_hold_en(OTHER);
    gpio_set_level(OTHER, 0);
    step("GPIO9 set low on hold: high");
    esp_restart();
}
