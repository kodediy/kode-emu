idf_component_register(SRCS "main.c" REQUIRES ulp PRIV_REQUIRES esp_driver_gpio esp_driver_usb_serial_jtag vfs esp_timer)
ulp_embed_binary(ulp_main "lp/main.c" "main.c")
