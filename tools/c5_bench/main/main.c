/* What an ESP32-C5 does by itself that esp-emu leaves out, tried one by one and
 * told on its console. A build has one part of it: see README.md. */
#include <stdio.h>

#include "bench.h"
#include "sdkconfig.h"

void app_main(void)
{
#if CONFIG_BENCH_NETWORK
    network();
#else
    asleep();
#endif
    printf("DONE\n");
}
