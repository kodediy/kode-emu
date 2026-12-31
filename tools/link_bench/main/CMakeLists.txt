idf_component_register(SRCS main.c PRIV_REQUIRES esp_driver_gpio esp_driver_i2c esp_driver_ppa esp_driver_dma esp_lcd esp_timer esp_psram esp_mm esp_hw_support hal)
# A 24-bit picture of 410 x 502 is not a whole number of the DMA's 64-bit words: see main.c.
target_link_libraries(${COMPONENT_LIB} INTERFACE "-Wl,--wrap=dw_gdma_lli_config_transfer")
target_compile_options(${COMPONENT_LIB} PRIVATE -Wno-missing-field-initializers)
