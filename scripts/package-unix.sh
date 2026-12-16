#!/bin/sh
# Pack a release build into a tar.gz: binary, .desktop file, icon, licences.
#   scripts/package-unix.sh <os> <arch> [outdir]     e.g. linux x86_64, openbsd arm64
# Run after `cargo build --release`, on the machine that built it.
set -eu
cd "$(dirname "$0")/.."
os=$1 arch=$2 out=${3:-dist}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name="localsend-gui-$version-$os-$arch"
mkdir -p "$out"
tmp=$(mktemp -d)
d="$tmp/$name"
mkdir -p "$d"
cp target/release/localsend-gui "$d/"
cp packaging/io.github.jooray.localsend-gui.desktop packaging/icon/localsend-gui.png README.md LICENSE-MIT LICENSE-APACHE NOTICE "$d/"
tar czf "$out/$name.tar.gz" -C "$tmp" "$name"
rm -rf "$tmp"
echo "$out/$name.tar.gz"
