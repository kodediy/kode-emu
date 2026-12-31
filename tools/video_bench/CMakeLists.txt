cmake_minimum_required(VERSION 3.16)
# The H.264 encoder's driver, from https://github.com/espressif/esp-h264-component
set(EXTRA_COMPONENT_DIRS "$ENV{ESP_H264}")
set(COMPONENTS main)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(video_bench)
