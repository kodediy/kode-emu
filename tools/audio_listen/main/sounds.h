// Made by sounds.py.
#pragma once
#include <stdint.h>
// Samples of each piece in sounds.pcm.
static const int LONG[] = {296882, 460800, 343680};
// What makes it as loud: a piece, as it is, by the chip and by software.
static const float GAIN[][3] = {{0.344689f, 0.89017139f, 0.51168205f}, {0.46651642f, 1.0f, 0.42832607f}, {0.28038007f, 0.6875988f, 0.5440841f}};
// The same at the most: as it is, by software, and by software before the limiter.
static const float MOST[][3] = {{1.0f, 0.51168205f, 1.585f}, {1.0f, 0.80152684f, 1.585f}, {1.0f, 0.5440841f, 1.585f}};
// B0, B1, A1 for the registers 0x38, 0x3C and 0x40.
static const uint32_t CHIP[] = {0x0454edff, 0x2453addf, 0x014be7ff};
// b0, b1, b2, a1, a2 of each.
static const float SOFT[][5] = {{0.97728217f, -1.9545643f, 0.97728217f, -1.9539078f, 0.95522091f},
    {1.0671225f, -1.8926491f, 0.82970958f, -1.8926491f, 0.89683205f},
    {0.97098096f, -1.8817281f, 0.93709463f, -1.8817281f, 0.90807559f},
    {0.96232513f, -1.8216658f, 0.89986751f, -1.8216658f, 0.86219264f},
    {0.7807115f, -0.74425876f, 0.53885186f, -0.74425876f, 0.31956336f},
    {1.1585761f, -0.61084058f, 0.25110388f, -0.39596021f, 0.19479958f}};
