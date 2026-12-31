idf_component_register(SRCS main.c REQUIRES esp_driver_tsens esp_driver_ana_cmpr esp_driver_parlio esp_driver_bitscrambler
    esp_driver_sdm esp_driver_gpio esp_driver_twai esp_driver_rmt esp_driver_uart esp_driver_pcnt esp_driver_ledc
    esp_driver_mcpwm esp_driver_gptimer esp_driver_i2s esp_driver_spi esp_adc esp_timer esp_hw_support esp_mm ulp)
ulp_embed_binary(lp_main "lp/main.c" "main.c")
