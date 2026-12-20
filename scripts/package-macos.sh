#!/usr/bin/env bash
# Builds dist/Mostrazo-<version>-macos.zip: Mostrazo.app without a developer signature. Runs on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\([0-9.]*\)"/\1/p' Cargo.toml | head -n1)
cargo build --release --locked
app=target/package/Mostrazo.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
cp target/release/mostrazo "$app/Contents/MacOS/"
cp LICENSE "$app/Contents/Resources/LICENSE.txt"
sed "s/VERSION/$version/" packaging/macos/Info.plist > "$app/Contents/Info.plist"
set=target/package/mostrazo.iconset
rm -rf "$set"; mkdir -p "$set"
for s in 16 32 128 256; do sips -z $s $s assets/icon.png --out "$set/icon_${s}x${s}.png" >/dev/null; done
iconutil -c icns "$set" -o "$app/Contents/Resources/mostrazo.icns"
codesign --force --sign - "$app" # ad hoc: Apple silicon refuses to run unsigned code
ditto -c -k --keepParent "$app" "dist/Mostrazo-$version-macos.zip"
echo "built dist/Mostrazo-$version-macos.zip"
