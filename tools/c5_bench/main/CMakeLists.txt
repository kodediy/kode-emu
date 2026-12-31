idf_component_register(SRCS "main.c" "asleep.c" "network.c"
                       PRIV_REQUIRES driver esp_driver_gpio esp_driver_uart esp_event esp_hw_support esp_netif
                                     esp_pm esp_rom esp_system esp_timer esp_wifi nvs_flash)
