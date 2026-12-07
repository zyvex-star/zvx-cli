#!/bin/sh
# Bangun biner rilis + berkas checksum dengan nama yang dipakai paket npm.
# Jalankan DI platform targetnya (di Termux → zvx-android-arm64). Pakai: sh scripts/release-assets.sh
set -e
cd "$(dirname "$0")/.."
cargo build --release
case "$(uname -o 2>/dev/null)-$(uname -m)" in
  Android-aarch64)   A=zvx-android-arm64 ;;
  GNU/Linux-x86_64)  A=zvx-linux-x86_64 ;;
  GNU/Linux-aarch64) A=zvx-linux-arm64 ;;
  *) echo "platform ini belum didukung untuk rilis"; exit 1 ;;
esac
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
mkdir -p dist-assets
cp target/release/zvx "dist-assets/$A"
( cd dist-assets && sha256sum "$A" > "$A.sha256" )
echo "Siap  : dist-assets/$A ($(du -h "dist-assets/$A" | cut -f1)) + $A.sha256"
echo "Unggah: gh release upload v$V dist-assets/$A dist-assets/$A.sha256 --clobber"
