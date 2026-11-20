#!/usr/bin/env bash
# Builds a release of the desktop app and lays it out as target/package/Otofu.app,
# with the fonts and their licences inside, so that it runs with no repository
# around it. The bundle is not signed or notarised.
# Run ./scripts/fetch-assets.sh first.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/target/package/Otofu.app"
fonts="$root/assets/fonts"

if [ ! -d "$fonts" ]; then
  echo "package-macos: $fonts is missing; run scripts/fetch-assets.sh first" >&2
  exit 1
fi

cargo build --release -p otofu-app --manifest-path "$root/Cargo.toml"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/assets"
cp "$root/target/release/otofu-app" "$app/Contents/MacOS/otofu-app"
sed "s/@VERSION@/$version/g" "$root/crates/otofu-app/macos/Info.plist" > "$app/Contents/Info.plist"
cp "$root/crates/otofu-app/icon/Otofu.icns" "$app/Contents/Resources/Otofu.icns"
cp -R "$fonts" "$app/Contents/Resources/assets/fonts"

echo "package-macos: $app"
