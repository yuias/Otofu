#!/usr/bin/env bash
# Builds the engine for the browser and writes the JavaScript bindings.
#
# The output lands in pkg/ and is not committed: it is built from the crate,
# and a checked-in copy could only ever disagree with it. It moves under web/
# once a front end is there to read it.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/pkg"

if ! rustup target list --installed | grep -qx "wasm32-unknown-unknown"; then
  echo "the wasm32-unknown-unknown target is not installed." >&2
  echo "  rustup target add wasm32-unknown-unknown" >&2
  exit 1
fi

# wasm-pack carries the matching wasm-bindgen with it, so the bindings cannot
# fall out of step with the crate they were generated from.
if ! command -v wasm-pack >/dev/null 2>&1; then
  echo "wasm-pack is not on the path." >&2
  echo "  cargo install wasm-pack" >&2
  exit 1
fi

wasm-pack build "$root/crates/otofu-wasm" \
  --target web \
  --out-dir "$out" \
  --out-name otofu \
  "$@"

echo "wrote $out"
