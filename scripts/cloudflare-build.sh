#!/usr/bin/env bash
set -euo pipefail

# Cloudflare Workers Builds entrypoint.
#
# The build image ships Node but no Rust toolchain, so we install
# rustup + wasm-pack on the fly, then run the same pipeline used locally.
# Nothing under ~/.cargo or assets/ is cached between builds, so the toolchain
# install and the font downloads run on every build.
#
# Workers Builds settings:
#   Root directory:  web
#   Build command:   pnpm run cloudflare:build
#   Deploy command:  pnpm exec wrangler deploy   (reads web/wrangler.jsonc)

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# fetch-assets.sh skips the Japanese font without unzip, and the front end
# imports that font, so the build would fail later with a less clear error.
if ! command -v unzip >/dev/null 2>&1; then
  echo "unzip is required to fetch the Japanese text font." >&2
  exit 1
fi

# 1. Install Rust (stable, minimal profile) non-interactively.
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
  | sh -s -- -y --default-toolchain stable --profile minimal
# shellcheck source=/dev/null
. "$HOME/.cargo/env"

# 2. Add the wasm target and install wasm-pack from its prebuilt binary, which
#    is faster than `cargo install`. init.sh uses bash-isms, so pipe to bash.
rustup target add wasm32-unknown-unknown
curl --proto '=https' --tlsv1.2 -sSf \
  https://wasm-bindgen.github.io/wasm-pack/installer/init.sh | bash

# 3. The fonts are not in the repository; the front end imports them by URL.
bash "$root/scripts/fetch-assets.sh"

# 4. Build the engine, then the Svelte app.
cd "$root/web"
pnpm install --frozen-lockfile
pnpm run wasm
pnpm run build
