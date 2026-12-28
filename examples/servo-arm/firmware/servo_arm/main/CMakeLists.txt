idf_component_register(
    SRCS "servo_arm_main.c"
    INCLUDE_DIRS "."
    REQUIRES kode kode_screen esp_driver_mcpwm
)
