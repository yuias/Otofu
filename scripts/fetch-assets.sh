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

# Text fonts. Titles, part names and instructions are set in these; a score
# whose text is plain ASCII renders without them, in one of the PDF standard
# fonts, so neither download is required to build or to test.
grotesk_rev="73d02b98d4d9c3cb0532fb0c72f5e1597a46f106"
grotesk="https://raw.githubusercontent.com/RandomMaerks/Overused-Grotesk/$grotesk_rev"

fetch "$grotesk/fonts/otf/OverusedGrotesk-Roman.otf" "$fonts/OverusedGrotesk-Roman.otf"
fetch "$grotesk/LICENSE.txt"                         "$fonts/OverusedGrotesk-LICENSE.txt"

# Source Han Sans covers the Japanese that the grotesque does not. Adobe ships
# it only as an archive, so this step needs unzip and is skipped without it.
han_rev="2.005R"
han="https://github.com/adobe-fonts/source-han-sans/releases/download/$han_rev/17_SourceHanSansJP.zip"
han_otf="$fonts/SourceHanSansJP-Regular.otf"

if [ -f "$han_otf" ]; then
  echo "skip  $(basename "$han_otf") (already present)"
elif ! command -v unzip >/dev/null 2>&1; then
  echo "skip  $(basename "$han_otf") (needs unzip; Japanese text will not set)"
else
  echo "fetch $(basename "$han_otf")"
  archive="$(mktemp)"
  curl -fsSL "$han" -o "$archive"
  unzip -j -o "$archive" "SubsetOTF/JP/SourceHanSansJP-Regular.otf" -d "$fonts" >/dev/null
  unzip -p "$archive" "LICENSE.txt" > "$fonts/SourceHanSans-LICENSE.txt"
  rm -f "$archive"
fi

echo "done -> assets/fonts"
