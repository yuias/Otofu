#!/usr/bin/env bash
# Builds a release of the desktop app for Apple silicon and lays it out as
# target/package/Otofu.app, with the command line, the fonts and all licence
# texts inside, so that it runs with no repository around it. Beside it goes a
# disk image of the bundle and the documentation, named after the version. The
# bundle is signed ad hoc only, and not notarised.
# Run ./scripts/fetch-assets.sh first.
#
# Works on macOS, and elsewhere with cargo-zigbuild, zig, rcodesign and xorriso
# on the path.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/target/package/Otofu.app"
fonts="$root/assets/fonts"

if [ ! -d "$fonts" ]; then
  echo "package-macos: $fonts is missing; run scripts/fetch-assets.sh first" >&2
  exit 1
fi

target=aarch64-apple-darwin
build=(--release --locked -p otofu-app -p otofu-cli --features otofu-app/musx,otofu-cli/musx --target "$target" --manifest-path "$root/Cargo.toml")
if [ "$(uname -s)" = Darwin ]; then
  cargo build "${build[@]}"
else
  # zig brings the C headers and libSystem, but no frameworks. Apple's SDK may
  # only be used on Apple hardware, so packaging/macos-sdk-stubs names just the
  # symbols the app imports. If an update makes the link fail with "undefined
  # symbol", add that symbol to the .tbd file of the framework that exports it.
  # The deployment target is rustc's own default; zig's is newer.
  MACOSX_DEPLOYMENT_TARGET=11.0 SDKROOT="$root/packaging/macos-sdk-stubs" \
    cargo zigbuild "${build[@]}"
fi
binaries="$root/target/$target/release"

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n 1)"
archive="$root/target/package/Otofu-$version-macos-arm64.dmg"

rm -rf "$app" "$archive"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/assets"
cp "$binaries/otofu-app" "$binaries/otofu" "$app/Contents/MacOS/"
sed "s/@VERSION@/$version/g" "$root/crates/otofu-app/macos/Info.plist" > "$app/Contents/Info.plist"
cp "$root/crates/otofu-app/icon/Otofu.icns" "$app/Contents/Resources/Otofu.icns"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE"
python3 "$root/packaging/third_party_notices.py" "$target" "$app/Contents/Resources/THIRD-PARTY-NOTICES.txt"
cp -R "$fonts" "$app/Contents/Resources/assets/fonts"

# The linker signs only the executables. Without a signature over the whole
# bundle, macOS calls a downloaded copy damaged and offers no way to open it.
if [ "$(uname -s)" = Darwin ]; then
  codesign --force --sign - "$app/Contents/MacOS/otofu"
  codesign --force --sign - "$app"
else
  rcodesign sign "$app"
fi

# The link lets the app be dragged into Applications from the mounted image.
image="$root/target/package/image"
rm -rf "$image"
mkdir "$image"
cp -R "$app" "$root/README.md" "$root/docs" "$root/LICENSE" "$image/"
ln -s /Applications "$image/Applications"
if [ "$(uname -s)" = Darwin ]; then
  hdiutil create -volname Otofu -srcfolder "$image" -format UDZO "$archive"
else
  # macOS mounts an ISO 9660 image under the .dmg extension. -R keeps the file
  # modes; -r would make the files read-only, and xattr could then not clear the
  # quarantine flag.
  xorriso -as mkisofs -V Otofu -R -o "$archive" "$image"
fi
rm -rf "$image"

echo "package-macos: $app"
echo "package-macos: $archive"
