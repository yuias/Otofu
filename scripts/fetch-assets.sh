#!/usr/bin/env bash
# Downloads the third-party assets Otofu needs at runtime and in tests.
# Assets are not vendored into the repository; run this once after cloning.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
fonts="$root/assets/fonts"
mkdir -p "$fonts"

# Pinned to exact commits: the golden layout tests depend on Bravura's advance
# widths, so an upstream metadata bump must be an explicit update here.
bravura_rev="37b194378b710cc40e406ab6c4b07608bb9548ae"
smufl_rev="14acb17a6a479036f38e337396ed605fc4197b23"

bravura="https://raw.githubusercontent.com/steinbergmedia/bravura/$bravura_rev/redist"
smufl="https://raw.githubusercontent.com/w3c/smufl/$smufl_rev/metadata"

fetch() {
  local url="$1" dest="$2"
  if [ -f "$dest" ]; then
    echo "skip  $(basename "$dest") (already present)"
    return
  fi
  echo "fetch $(basename "$dest")"
  curl -fsSL "$url" -o "$dest"
}

fetch "$bravura/otf/Bravura.otf"  "$fonts/Bravura.otf"
# Upstream ships the SMuFL font metadata as Bravura.json; keep the spec name locally.
fetch "$bravura/Bravura.json"     "$fonts/bravura_metadata.json"
fetch "$bravura/OFL.txt"          "$fonts/Bravura-OFL.txt"
fetch "$smufl/glyphnames.json"    "$fonts/glyphnames.json"

echo "done -> assets/fonts"
