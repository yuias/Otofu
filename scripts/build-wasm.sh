#!/usr/bin/env bash
# Builds the engine for the browser and writes the JavaScript bindings.
#
# The output lands in pkg/ and is not committed: it is built from the crate,
# and a checked-in copy could only ever disagree with it. Whatever draws the
# pages is a separate project, so there is no package manifest here and nothing
# is published from this repository.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="$root/pkg"

if ! rustup target list --installed | grep -qx "wasm32-unknown-unknown"; then
  echo "the wasm32-unknown-unknown target is not installed." >&2
  echo "  rustup target add wasm32-unknown-unknown" >&2
  exit 1
fi

# The CLI writes the bindings the crate's attributes describe, so its version
# has to match the wasm-bindgen the crate was compiled against.
want="$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p;}' "$root/Cargo.lock")"
if ! command -v wasm-bindgen >/dev/null 2>&1; then
  echo "wasm-bindgen is not on the path." >&2
  echo "  cargo install -f wasm-bindgen-cli --version $want" >&2
  exit 1
fi
have="$(wasm-bindgen --version | awk '{print $2}')"
if [ "$have" != "$want" ]; then
  echo "wasm-bindgen $have is on the path, but the crate is built against $want." >&2
  echo "  cargo install -f wasm-bindgen-cli --version $want" >&2
  exit 1
fi

cargo build -p otofu-wasm --target wasm32-unknown-unknown --release
wasm-bindgen \
  --target web \
  --out-dir "$out" \
  --out-name otofu \
  "$root/target/wasm32-unknown-unknown/release/otofu_wasm.wasm"

echo "wrote $out"
