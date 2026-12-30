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

# Git for Windows brings no unzip, but the tar of Windows itself reads zip files.
windows_tar="${SYSTEMROOT:-}/System32/tar.exe"

# Source Han covers the Japanese the Latin faces do not. Adobe ships nothing
# smaller than an archive, so these steps are skipped where nothing can unpack it.
fetch_han() {
  local release="$1" archive_name="$2" otf="$3" licence="$4"
  local dest="$fonts/$(basename "$otf")"
  if [ -f "$dest" ]; then
    echo "skip  $(basename "$dest") (already present)"
    return
  fi
  local unzip=true
  if ! command -v unzip >/dev/null 2>&1; then
    unzip=false
    if [ ! -x "$windows_tar" ]; then
      echo "skip  $(basename "$dest") (needs unzip; Japanese text will not set)"
      return
    fi
  fi
  echo "fetch $(basename "$dest")"
  local tmp
  tmp="$(mktemp -d)"
  curl -fsSL "$release/$archive_name" -o "$tmp/font.zip"
  if $unzip; then
    unzip -q "$tmp/font.zip" "$otf" LICENSE.txt -d "$tmp"
  else
    "$windows_tar" -xf "$tmp/font.zip" -C "$tmp" "$otf" LICENSE.txt
  fi
  mv "$tmp/LICENSE.txt" "$fonts/$licence"
  mv "$tmp/$otf" "$dest"
  rm -rf "$tmp"
}

han_serif="https://github.com/adobe-fonts/source-han-serif/releases/download/2.003R"
han_sans="https://github.com/adobe-fonts/source-han-sans/releases/download/2.005R"

fetch_han "$han_serif" "12_SourceHanSerifJP.zip"   "SubsetOTF/JP/SourceHanSerifJP-Regular.otf" "SourceHanSerif-LICENSE.txt"
fetch_han "$han_sans" "17_SourceHanSansJP.zip"   "SubsetOTF/JP/SourceHanSansJP-Regular.otf" "SourceHanSans-LICENSE.txt"

echo "done -> assets/fonts"
