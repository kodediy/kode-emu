/* Kode Emu's network on each band, and the light sleep that ESP-IDF does by
 * itself while it is connected. */
#include <inttypes.h>
#include <stdio.h>
#include <sys/param.h>

#include "bench.h"
#include "esp_event.h"
#include "esp_netif.h"
#include "esp_pm.h"
#include "esp_timer.h"
#include "esp_wifi.h"
#include "freertos/FreeRTOS.h"
#include "freertos/event_groups.h"
#include "freertos/task.h"
#include "nvs_flash.h"
#include "sdkconfig.h"

static EventGroupHandle_t s_got;

static void on(void *arg, esp_event_base_t base, int32_t id, void *data)
{
    if (base == WIFI_EVENT && id == WIFI_EVENT_STA_CONNECTED) {
        printf("connected, channel %d\n", ((wifi_event_sta_connected_t *)data)->channel);
    } else if (base == WIFI_EVENT && id == WIFI_EVENT_STA_DISCONNECTED) {
        printf("disconnected, reason %d\n", ((wifi_event_sta_disconnected_t *)data)->reason);
    } else if (base == IP_EVENT && id == IP_EVENT_STA_GOT_IP) {
        printf("address " IPSTR "\n", IP2STR(&((ip_event_got_ip_t *)data)->ip_info.ip));
        xEventGroupSetBits(s_got, 1);
    }
}

static void band(const char *name, wifi_band_mode_t mode)
{
    ESP_ERROR_CHECK(esp_wifi_set_band_mode(mode));
    ESP_ERROR_CHECK(esp_wifi_scan_start(NULL, true));
    wifi_ap_record_t r[8];
    uint16_t n = 8;
    esp_wifi_scan_get_ap_records(&n, r);
    printf("%s: %d found\n", name, n);
    for (int i = 0; i < n; i++) {
        printf("  %s channel %d%s\n", (char *)r[i].ssid, r[i].primary, r[i].phy_11a ? " 11a" : "");
    }
    esp_wifi_connect();
    if (!(xEventGroupWaitBits(s_got, 1, pdTRUE, pdTRUE, pdMS_TO_TICKS(15000)) & 1)) {
        printf("no address\n");
    }
}

void network(void)
{
    s_got = xEventGroupCreate();
    ESP_ERROR_CHECK(nvs_flash_init());
    ESP_ERROR_CHECK(esp_netif_init());
    ESP_ERROR_CHECK(esp_event_loop_create_default());
    esp_netif_create_default_wifi_sta();
    wifi_init_config_t init = WIFI_INIT_CONFIG_DEFAULT();
    ESP_ERROR_CHECK(esp_wifi_init(&init));
    esp_event_handler_register(WIFI_EVENT, ESP_EVENT_ANY_ID, on, NULL);
    esp_event_handler_register(IP_EVENT, ESP_EVENT_ANY_ID, on, NULL);
    wifi_config_t config = {.sta = {.ssid = "kode-emu"}};
    ESP_ERROR_CHECK(esp_wifi_set_mode(WIFI_MODE_STA));
    ESP_ERROR_CHECK(esp_wifi_set_config(WIFI_IF_STA, &config));
    ESP_ERROR_CHECK(esp_wifi_start());
    ESP_ERROR_CHECK(esp_wifi_set_country_code("ES", true));

#if !CONFIG_PM_ENABLE
    band("2.4 GHz", WIFI_BAND_MODE_2G_ONLY);
    esp_wifi_disconnect();
    vTaskDelay(pdMS_TO_TICKS(100));
    band("5 GHz", WIFI_BAND_MODE_5G_ONLY);
    esp_wifi_disconnect();
    vTaskDelay(pdMS_TO_TICKS(100));
    band("both", WIFI_BAND_MODE_AUTO);
#else
    band("2.4 GHz", WIFI_BAND_MODE_2G_ONLY);
    esp_wifi_set_ps(WIFI_PS_MIN_MODEM);
    esp_pm_config_t pm = {.max_freq_mhz = 240, .min_freq_mhz = 48, .light_sleep_enable = true};
    ESP_ERROR_CHECK(esp_pm_configure(&pm));
    for (int i = 0; i < 4; i++) {
        int64_t t = esp_timer_get_time();
        vTaskDelay(pdMS_TO_TICKS(500));
        printf("500 ms are %" PRId64 " us, tick %" PRIu32 "\n", esp_timer_get_time() - t, xTaskGetTickCount());
    }
    esp_pm_dump_locks(stdout);
#endif
}
