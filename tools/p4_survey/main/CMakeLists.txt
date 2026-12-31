idf_component_register(SRCS main.c REQUIRES esp_driver_tsens esp_driver_bitscrambler esp_driver_sdm esp_driver_gpio
    esp_driver_twai esp_driver_rmt esp_driver_uart esp_driver_pcnt esp_driver_ledc esp_driver_mcpwm esp_driver_gptimer
    esp_driver_spi esp_driver_i2c esp_driver_i3c esp_driver_dma esp_adc esp_timer esp_hw_support esp_mm)
target_bitscrambler_add_src("transpose.bsasm")
