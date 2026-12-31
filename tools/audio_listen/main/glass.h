// The glass, written straight into the memory of its panel, a CO5300: no video and no picture kept here.
#pragma once

// After its reset, with the expander's P7 high. It says that it is loading.
void glass_up(void);
// Which equalizer, 0 to 2, what sounds, 0 to 2, and how many dB down, by threes to 18.
void glass_show(int way, int piece, int down_db);
