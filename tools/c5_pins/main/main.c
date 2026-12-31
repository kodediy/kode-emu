/* The wires between the C5 and the rest of the Kode Dot, by its own hands:
 * one source, built for the C5 and for the P4 (../c5_bench/README.md). */
#include <inttypes.h>
#include <stdio.h>

#include "driver/gpio.h"
#include "esp_sleep.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

/* Three light sleeps, each until @pin is high. */
static void sleep_until(int pin)
{
    ESP_ERROR_CHECK(gpio_wakeup_enable(pin, GPIO_INTR_HIGH_LEVEL));
    ESP_ERROR_CHECK(esp_sleep_enable_gpio_wakeup());
    for (int i = 0; i < 3; i++) {
        while (gpio_get_level(pin)) {
            vTaskDelay(1);
        }
        fflush(stdout);
        int64_t from = esp_timer_get_time();
        esp_err_t slept = esp_light_sleep_start();
        printf("PINS light sleep %d: %s, %" PRId64 " ms, causes 0x%" PRIx32 "\n", i, esp_err_to_name(slept),
               (esp_timer_get_time() - from) / 1000, esp_sleep_get_wakeup_causes());
    }
}

#if CONFIG_IDF_TARGET_ESP32C5

/* The C5: raises IO3 for 200 ms every two seconds, and tells the card's switch.
 * After 12 s it sleeps, three times, until its IO2 rises. */
void app_main(void)
{
    gpio_config_t card = {.pin_bit_mask = 1ULL << 6, .mode = GPIO_MODE_INPUT, .pull_up_en = GPIO_PULLUP_ENABLE};
    gpio_config_t wake = {.pin_bit_mask = 1ULL << 3, .mode = GPIO_MODE_OUTPUT};
    ESP_ERROR_CHECK(gpio_config(&card));
    ESP_ERROR_CHECK(gpio_config(&wake));
    int was = -1;
    for (int i = 0; i < 240; i++) {
        gpio_set_level(3, i % 40 >= 36);
        int level = gpio_get_level(6);
        if (level != was) {
            printf("PINS card switch %d\n", level);
            was = level;
        }
        vTaskDelay(pdMS_TO_TICKS(50));
    }
    gpio_config_t woken = {.pin_bit_mask = 1ULL << 2, .mode = GPIO_MODE_INPUT};
    ESP_ERROR_CHECK(gpio_config(&woken));
    sleep_until(2);
}

#else

/* The P4: watches GPIO2, then sleeps until it rises. */
void app_main(void)
{
    gpio_config_t woken = {.pin_bit_mask = 1ULL << 2, .mode = GPIO_MODE_INPUT};
    ESP_ERROR_CHECK(gpio_config(&woken));
    int was = -1;
    for (int64_t end = esp_timer_get_time() + 5000000; esp_timer_get_time() < end;) {
        int level = gpio_get_level(2);
        if (level != was) {
            printf("PINS wake line %d at %" PRId64 " ms\n", level, esp_timer_get_time() / 1000);
            was = level;
        }
        vTaskDelay(1);
    }
    sleep_until(2);
    /* And then it wakes the C5, 200 ms every two seconds. */
    gpio_config_t wakes = {.pin_bit_mask = 1ULL << 3, .mode = GPIO_MODE_OUTPUT};
    ESP_ERROR_CHECK(gpio_config(&wakes));
    for (;;) {
        gpio_set_level(3, 1);
        vTaskDelay(pdMS_TO_TICKS(200));
        gpio_set_level(3, 0);
        vTaskDelay(pdMS_TO_TICKS(1800));
    }
}

#endif
