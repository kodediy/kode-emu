#pragma once
/* What the LP core is asked to do: written by the main cores in ulp_job. */
enum {
    COUNT,     /* one more, and wait for the next alarm */
    MATHS,     /* its instructions, against known results */
    WAKE,      /* wake the main cores at the third alarm */
    LEVEL,     /* follow a pad, and copy it to another */
    CHARGER,   /* ask the charger for its first register, by the LP I2C */
    ALARM,     /* the LP timer as an interrupt */
    TALK,      /* say something, by its console and by its LP UART */
    ANSWER,    /* wait for the main cores to call, and answer */
};
#define PAD_IN  6 /* the buttons' line */
#define PAD_OUT 0
