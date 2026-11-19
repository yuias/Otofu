#!/usr/bin/env bash
# Validates MusicXML files against the MusicXML 4.0 schema.
#
# The schema is downloaded once into target/musicxml-schema/ and is not
# vendored: it is published under the W3C Community Final Specification
# Agreement, so the repository keeps a pin to it instead of a copy, as
# fetch-assets.sh does for the fonts. Delete that directory to fetch it again.
#
# Exits with xmllint's status (0 all valid, 3 any invalid, 5 schema failed to
# compile) and 2 when no file is given.
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "usage: $(basename "$0") FILE.musicxml..." >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
schema_dir="$root/target/musicxml-schema"

# Commit of the w3c/musicxml tag v4.0.
rev="799e2defb2ece0ae7bafe08dcbcac25b2c631d53"
base="https://raw.githubusercontent.com/w3c/musicxml/$rev/schema"

if ! command -v xmllint >/dev/null 2>&1; then
  echo "xmllint is not on the path." >&2
  echo "  macOS: it ships with the system; Debian/Ubuntu: apt install libxml2-utils" >&2
  exit 1
fi

if [ ! -d "$schema_dir" ]; then
  if ! command -v curl >/dev/null 2>&1; then
    echo "curl is not on the path; it downloads the schema." >&2
    exit 1
  fi

  # Fetched aside and moved into place at the end, so an interrupted download
  # cannot leave a half-filled directory that later runs would trust.
  mkdir -p "$root/target"
  tmp="$(mktemp -d "$root/target/musicxml-schema.XXXXXX")"
  trap 'rm -rf "$tmp"' EXIT

  for f in xml.xsd xlink.xsd musicxml.xsd; do
    echo "fetch $f" >&2
    curl -fsSL "$base/$f" -o "$tmp/$f"
  done

  # musicxml.xsd imports the other two by absolute URL, which --nonet refuses.
  # Pointing the imports at the copies beside it makes validation work offline.
  sed 's#schemaLocation="http://www.musicxml.org/xsd/\(x[a-z]*\.xsd\)"#schemaLocation="\1"#' \
    "$tmp/musicxml.xsd" > "$tmp/musicxml.xsd.rewritten"
  mv "$tmp/musicxml.xsd.rewritten" "$tmp/musicxml.xsd"

  mv "$tmp" "$schema_dir"
fi

exec xmllint --noout --nonet --schema "$schema_dir/musicxml.xsd" "$@"
