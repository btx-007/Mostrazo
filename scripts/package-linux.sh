#!/usr/bin/env bash
# Builds dist/mostrazo-<version>-linux-x64.tar.gz: the program, an icon, a menu entry and install.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\([0-9.]*\)"/\1/p' Cargo.toml | head -n1)
name="mostrazo-$version-linux-x64"
cargo build --release --locked
out="target/package/$name"
rm -rf "$out"
mkdir -p "$out" dist
cp target/release/mostrazo packaging/linux/mostrazo.desktop packaging/linux/install.sh "$out/"
cp assets/icon.png "$out/mostrazo.png"
cp LICENSE "$out/LICENSE.txt"
chmod +x "$out/install.sh" "$out/mostrazo"
tar -C target/package -czf "dist/$name.tar.gz" "$name"
echo "built dist/$name.tar.gz"
