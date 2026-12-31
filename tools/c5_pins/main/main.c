/* The two wires between the C5 and the rest of the Kode Dot, by its own hands:
 * one source, built for the C5 and for the P4 (README.md of ../c5_bench). */
#include <inttypes.h>
#include <stdio.h>

#include "driver/gpio.h"
#include "esp_sleep.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"

#if CONFIG_IDF_TARGET_ESP32C5

/* The C5: raises IO3 for 200 ms every two seconds, and tells the card's switch. */
void app_main(void)
{
    gpio_config_t card = {.pin_bit_mask = 1ULL << 6, .mode = GPIO_MODE_INPUT, .pull_up_en = GPIO_PULLUP_ENABLE};
    gpio_config_t wake = {.pin_bit_mask = 1ULL << 3, .mode = GPIO_MODE_OUTPUT};
    ESP_ERROR_CHECK(gpio_config(&card));
    ESP_ERROR_CHECK(gpio_config(&wake));
    int was = -1;
    for (int i = 0;; i++) {
        gpio_set_level(3, i % 40 >= 36);
        int level = gpio_get_level(6);
        if (level != was) {
            printf("PINS card switch %d\n", level);
            was = level;
        }
        vTaskDelay(pdMS_TO_TICKS(50));
    }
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
    ESP_ERROR_CHECK(gpio_wakeup_enable(2, GPIO_INTR_HIGH_LEVEL));
    ESP_ERROR_CHECK(esp_sleep_enable_gpio_wakeup());
    for (int i = 0; i < 3; i++) {
        while (gpio_get_level(2)) {
            vTaskDelay(1);
        }
        fflush(stdout);
        int64_t from = esp_timer_get_time();
        esp_err_t slept = esp_light_sleep_start();
        printf("PINS light sleep %d: %s, %" PRId64 " ms, causes 0x%" PRIx32 "\n", i, esp_err_to_name(slept),
               (esp_timer_get_time() - from) / 1000, esp_sleep_get_wakeup_causes());
    }
}

#endif
