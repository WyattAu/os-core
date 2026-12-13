#!/usr/bin/env bash
# The wasm lane (io-lanes.md rule 4): the pure-logic crates build for
# both wasm targets. Native-only crates (omniosk, the kernel, omni-io,
# the servers) are deliberately absent: a wasm leg there would need a
# stubbed kernel loop, which the lane rules forbid.
set -euo pipefail
cd "$(dirname "$0")/.."

LANE=(
    -p omni-core
    -p omni-ring
    -p omni-cap
    -p omni-md
    -p omni-sbe
    -p omni-order
    -p omni-dsl
    -p omni-task
    -p omni-heap
    -p omni-tick
)

for target in wasm32-unknown-unknown wasm32-wasip1; do
    echo "== $target"
    cargo check --locked --target "$target" "${LANE[@]}"
done
echo "wasm: OK (build-only: no wasm test runner is wired yet)"
