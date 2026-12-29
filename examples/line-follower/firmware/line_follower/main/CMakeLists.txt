idf_component_register(
    SRCS "app_main.c" "app_ao.c" "line.c" "distance.c" "screen.c"
    INCLUDE_DIRS "."
    REQUIRES kode kode_screen robotics robotics_sys esp_driver_i2c
)
