# The Kode Dot as a USB host: a keyboard, a mouse, a disk and a serial port on
# its USB-C, with ESP-IDF's own host library and Espressif's class drivers.
#
# ESP_USB is a clone of https://github.com/espressif/esp-usb, whose drivers are
# used as they are (the component manager would fetch the same ones).
cmake_minimum_required(VERSION 3.16)
if(NOT DEFINED ENV{ESP_USB})
    message(FATAL_ERROR "set ESP_USB to a clone of https://github.com/espressif/esp-usb")
endif()
set(EXTRA_COMPONENT_DIRS
    $ENV{ESP_USB}/host/class/hid/usb_host_hid
    $ENV{ESP_USB}/host/class/msc/usb_host_msc
    $ENV{ESP_USB}/host/class/cdc/usb_host_cdc_acm)
set(COMPONENTS main)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(usb_host_bench)
