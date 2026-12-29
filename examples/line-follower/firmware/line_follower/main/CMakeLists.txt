idf_component_register(
    SRCS "line_follower_main.c" "distance.c"
    INCLUDE_DIRS "."
    REQUIRES kode kode_screen robotics esp_driver_i2c
)
