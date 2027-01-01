#!/bin/sh
# The host suites: kode-emu's Rust (the chips, cosim, the binary's units),
# the binary from outside against the fake esp-emu, and the page's sim.js
# and ui/'s modules in node (when there is one).
set -e
cd "$(dirname "$0")/.."
cargo test -q
cargo build --release -q -p kode-emu
.venv/bin/pytest -q -m "not emu" tests
if command -v node >/dev/null; then node --test tests/test_page.mjs tests/test_route.mjs tests/test_sound.mjs tests/test_still.mjs tests/test_near.mjs tests/test_plan.mjs; else echo "no node: the page's tests not run"; fi
