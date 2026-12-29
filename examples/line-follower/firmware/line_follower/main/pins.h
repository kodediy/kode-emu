/* Made by Kode Emu from hardware/circuit.json. Do not edit: change the circuit. */
#pragma once

#define DISTANCE_SENSOR_SCL  8
#define DISTANCE_SENSOR_SDA  9
#define LINE_SENSOR_OUT1     16
#define LINE_SENSOR_OUT2     17
#define LINE_SENSOR_OUT3     18
#define SERVO                ROBOTICS_SERVO_1
#define TT_MOTOR_LEFT        ROBOTICS_MOTOR_A
#define TT_MOTOR_RIGHT       ROBOTICS_MOTOR_B

/* It stays in the compiled app: by it Kode Emu knows which wires it was made for. */
__attribute__((used, retain)) static const char kode_pins[] = "kode-pins:84de6036";
