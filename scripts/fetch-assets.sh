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
# fonts, so none of these downloads is required to build or to test.
#
# Source Serif and Source Han Serif are the default pairing. Overused Grotesk
# and Source Han Sans are fetched alongside them so that --text-font can ask
# for a sans instead.

serif_rev="5f220b17d27ed64873f22cde0dd593685387bd19"
serif="https://raw.githubusercontent.com/adobe-fonts/source-serif/$serif_rev"

fetch "$serif/OTF/SourceSerif4-Regular.otf" "$fonts/SourceSerif4-Regular.otf"
fetch "$serif/OTF/SourceSerif4-It.otf"      "$fonts/SourceSerif4-It.otf"
fetch "$serif/OTF/SourceSerif4-Bold.otf"    "$fonts/SourceSerif4-Bold.otf"
fetch "$serif/OTF/SourceSerif4-BoldIt.otf"  "$fonts/SourceSerif4-BoldIt.otf"
fetch "$serif/LICENSE.md"                   "$fonts/SourceSerif-LICENSE.md"

grotesk_rev="73d02b98d4d9c3cb0532fb0c72f5e1597a46f106"
grotesk="https://raw.githubusercontent.com/RandomMaerks/Overused-Grotesk/$grotesk_rev"

fetch "$grotesk/fonts/otf/OverusedGrotesk-Roman.otf" "$fonts/OverusedGrotesk-Roman.otf"
fetch "$grotesk/fonts/otf/OverusedGrotesk-Italic.otf" "$fonts/OverusedGrotesk-Italic.otf"
fetch "$grotesk/LICENSE.txt"                         "$fonts/OverusedGrotesk-LICENSE.txt"

# Source Han covers the Japanese the Latin faces do not. Adobe ships nothing
# smaller than an archive, so these steps need unzip and are skipped without it.
fetch_han() {
  local release="$1" archive_name="$2" otf="$3" licence="$4"
  local dest="$fonts/$(basename "$otf")"
  if [ -f "$dest" ]; then
    echo "skip  $(basename "$dest") (already present)"
    return
  fi
  if ! command -v unzip >/dev/null 2>&1; then
    echo "skip  $(basename "$dest") (needs unzip; Japanese text will not set)"
    return
  fi
  echo "fetch $(basename "$dest")"
  local tmp
  tmp="$(mktemp)"
  curl -fsSL "$release/$archive_name" -o "$tmp"
  unzip -j -o "$tmp" "$otf" -d "$fonts" >/dev/null
  unzip -p "$tmp" "LICENSE.txt" > "$fonts/$licence"
  rm -f "$tmp"
}

han_serif="https://github.com/adobe-fonts/source-han-serif/releases/download/2.003R"
han_sans="https://github.com/adobe-fonts/source-han-sans/releases/download/2.005R"

fetch_han "$han_serif" "12_SourceHanSerifJP.zip"   "SubsetOTF/JP/SourceHanSerifJP-Regular.otf" "SourceHanSerif-LICENSE.txt"
fetch_han "$han_sans" "17_SourceHanSansJP.zip"   "SubsetOTF/JP/SourceHanSansJP-Regular.otf" "SourceHanSans-LICENSE.txt"

# The desktop app's interface font, in the three weights its style uses. These
# are static instances: they render the same weights as the variable font, and
# need no variation support from the text stack.
mplus_rev="1eb0680dfc3e5d42db28392964e7e5dfc9e8aea8"
mplus="https://raw.githubusercontent.com/coz-m/MPLUS_FONTS/$mplus_rev"

fetch "$mplus/fonts/MPLUS2/ttf/MPLUS2-Regular.ttf"  "$fonts/MPLUS2-Regular.ttf"
fetch "$mplus/fonts/MPLUS2/ttf/MPLUS2-Medium.ttf"   "$fonts/MPLUS2-Medium.ttf"
fetch "$mplus/fonts/MPLUS2/ttf/MPLUS2-SemiBold.ttf" "$fonts/MPLUS2-SemiBold.ttf"
fetch "$mplus/OFL.txt"                              "$fonts/MPLUS2-OFL.txt"

echo "done -> assets/fonts"
