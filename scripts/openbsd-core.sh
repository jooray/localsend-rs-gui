#!/bin/sh
# OpenBSD: build the pinned LocalSend core with our one-line fix.
#
# The core (v1.19.1) calls socket2's TcpKeepalive::with_interval, which does
# not exist on OpenBSD, so it does not compile there. This script downloads
# the release tarball of the core (no git needed, and it skips the huge
# Flutter submodule the git checkout drags in), applies
# patches/0001-core-openbsd-tcp-keepalive.patch and points cargo at the
# result through .cargo/config.toml. Run it once in the project directory;
# `cargo build --release` then works as on any other system.
#
# Upstream fix: gate that one call with #[cfg(not(target_os = "openbsd"))].
set -eu

cd "$(dirname "$0")/.."
tag=$(sed -n 's/^localsend = .*tag = "\([^"]*\)".*/\1/p' Cargo.toml)
[ -n "$tag" ] || { echo "cannot find the core tag in Cargo.toml" >&2; exit 1; }
dest=vendor/localsend-core

rm -rf "$dest" vendor/core.tar.gz vendor/unpack
mkdir -p vendor
url="https://github.com/localsend/localsend/archive/refs/tags/$tag.tar.gz"
echo "fetching $url"
if command -v ftp >/dev/null 2>&1 && [ "$(uname -s)" = OpenBSD ]; then
	ftp -o vendor/core.tar.gz "$url"
else
	curl -fsSL -o vendor/core.tar.gz "$url"
fi
top="localsend-${tag#v}"
mkdir -p vendor/unpack
# OpenBSD's tar has no --strip-components: unpack, then move.
tar xzf vendor/core.tar.gz -C vendor/unpack "$top/packages/core"
mkdir -p "$dest/packages"
mv "vendor/unpack/$top/packages/core" "$dest/packages/core"
rm -rf vendor/core.tar.gz vendor/unpack
patch -d "$dest" -p1 < patches/0001-core-openbsd-tcp-keepalive.patch

mkdir -p .cargo
cat > .cargo/config.toml <<CFG
# Written by scripts/openbsd-core.sh
[patch."https://github.com/localsend/localsend"]
localsend = { path = "$(pwd)/$dest/packages/core" }
CFG
echo "done: cargo now uses $dest"
