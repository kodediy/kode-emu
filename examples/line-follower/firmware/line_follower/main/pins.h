/* Made by Kode Emu from hardware/circuit.json. Do not edit: change the circuit. */
#pragma once

/* Of each _POSITION, robotics_header_position() gives the pin: the module goes in either way round. */
#define DISTANCE_SENSOR_SCL_POSITION  ROBOTICS_BSP_POSITION_I2C_SCL
#define DISTANCE_SENSOR_SDA_POSITION  ROBOTICS_BSP_POSITION_I2C_SDA
#define LINE_SENSOR_OUT1_POSITION     ROBOTICS_BSP_POSITION_J404_3
#define LINE_SENSOR_OUT2_POSITION     ROBOTICS_BSP_POSITION_J404_4
#define LINE_SENSOR_OUT3_POSITION     ROBOTICS_BSP_POSITION_J404_5
#define SERVO                         ROBOTICS_SERVO_1
#define TT_MOTOR_LEFT                 ROBOTICS_MOTOR_A
#define TT_MOTOR_RIGHT                ROBOTICS_MOTOR_B

/* It stays in the compiled app: by it Kode Emu knows which wires it was made for. */
__attribute__((used, retain)) static const char kode_pins[] = "kode-pins:15aaf472";
