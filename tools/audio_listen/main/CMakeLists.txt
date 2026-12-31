idf_component_register(SRCS main.c glass.c REQUIRES esp_driver_i2c esp_driver_i2s esp_driver_gpio esp_driver_usb_serial_jtag esp_hw_support esp_lcd esp_timer esp_hosted esp_event)
# With its sounds inside, for Kode Emu: a real one is given them by run.py.
if(NOT "$ENV{SOUNDS}" STREQUAL "")
  target_add_binary_data(${COMPONENT_LIB} "$ENV{SOUNDS}" BINARY)
  target_compile_definitions(${COMPONENT_LIB} PRIVATE INSIDE)
endif()
# Each as loud as it can be, and not as loud as the others.
if("$ENV{MOST_LOUD}")
  target_compile_definitions(${COMPONENT_LIB} PRIVATE MOST_LOUD)
endif()
