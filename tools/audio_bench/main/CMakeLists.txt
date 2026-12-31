idf_component_register(SRCS "main.c" REQUIRES esp_driver_i2c esp_driver_i2s esp_driver_gpio esp_timer esp_hosted esp_event)
if(DEFINED ENV{AUTO})
 target_compile_definitions(${COMPONENT_LIB} PRIVATE AUTO)
endif()
