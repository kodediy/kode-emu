idf_component_register(SRCS "main.c" "jpeg.c" "ppa.c" "h264.c"
                       PRIV_REQUIRES esp_driver_jpeg esp_driver_ppa esp_h264 esp_timer esp_mm esp_psram)
