#!/bin/sh
# Build localsend-gui.app (universal, ad-hoc signed) and a .dmg, on macOS.
#   scripts/package-macos.sh [outdir]      default outdir: dist
# Needs: rustup targets aarch64-apple-darwin and x86_64-apple-darwin.
set -eu
cd "$(dirname "$0")/.."
out=${1:-dist}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p "$out"
out=$(cd "$out" && pwd)

for t in aarch64-apple-darwin x86_64-apple-darwin; do
	cargo build --release --target "$t"
done

app="$out/localsend-gui.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/localsend-gui" \
	target/aarch64-apple-darwin/release/localsend-gui \
	target/x86_64-apple-darwin/release/localsend-gui
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"

iconset=$(mktemp -d)/localsend-gui.iconset
mkdir -p "$iconset"
src=packaging/icon/localsend-gui.png
for s in 16 32 128 256 512; do
	sips -z $s $s "$src" --out "$iconset/icon_${s}x${s}.png" >/dev/null
	sips -z $((s * 2)) $((s * 2)) "$src" --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/localsend-gui.icns"

codesign --force --deep -s - "$app"
codesign --verify --deep --strict "$app"

dmg="$out/localsend-gui-$version-macos-universal.dmg"
stage=$(mktemp -d)
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
rm -f "$dmg"
hdiutil create -volname "localsend-gui $version" -srcfolder "$stage" -ov -format UDZO "$dmg" >/dev/null
echo "$dmg"
