A printer is one JSON file. Every figure is a fact about that printer: look it up, do not guess it. The sources, from
best to worst: the printer itself over the network, its maker, the public profiles of other slicers, its manual. If a
figure is a guess, say so in `from`. Lengths are in mm, times in seconds, temperatures in °C.

- `format`: 1.
- `name`: the maker and the model.
- `talks`: `klipper`, or `anycubic` for the Kobra ones with Kobra OS.
- `bed`: `wide`, `deep` and `high`, what it can print; `corner_out`, two numbers, if the front left corner is not free.
- `nozzle`: 0.4, the only one for now.
- `moves`: `accel` in mm/s²; `travel` in mm/s, with no plastic; `corner` in mm/s, the speed at a square corner;
  `retract` and `retract_speed` in mm/s; `melts` in mm³/s, what its hot end melts of PLA; `ready`, what it takes from
  the start to the first line.
- `most`: the hottest its `nozzle` and its `bed` may go.
- `plastics`: by name (`PLA`, `PETG`…), each with `nozzle`, `bed`, `density` in g/cm³, `fan` in % and `layer`, the
  least that a layer may take.
- `start` and `end`: a list of orders, one in each line. Between braces goes what changes from one print to another:
  `{nozzle}`, `{bed}`, `{cool}` (the nozzle, 20 less), `{plastic}`, `{x}`, `{y}`, `{wide}` and `{deep}` (the part of the
  bed in use), `{clear}` (just above the piece) and `{low}` (25 above it, if there is room). The fewer orders the
  better: no purge line, as a line around each piece does that.
- `reels`, only if it changes the plastic by itself: `count`, how many it holds; `change`, a list of orders with
  `{reel}`, from 0; `seconds` and `purge` (mm of filament), what a change takes and throws away.
- `beside`, only if its maker says it: to finish a piece before the next one, how far `around` the nozzle has to stay
  from a finished one, and how high that may be to pass `under` the rod.
- `from`: where `bed`, `moves`, `most`, `plastics`, `start`, `end`, `reels` and `beside` come from, a link for each.
