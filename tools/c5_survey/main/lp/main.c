#include <stdint.h>
#include "ulp_lp_core_utils.h"
volatile uint32_t beats;
int main(void)
{
    beats++;
    return 0;
}
