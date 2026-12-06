#!/data/data/com.termux/files/usr/bin/sh
# Pasang ZVX di Termux. BELUM diuji di perangkat Android oleh pembuatnya — laporkan bila ada galat.
set -e
pkg update -y
pkg install -y rust clang python git
cd "$(dirname "$0")/.."
cargo install --path . --locked 2>/dev/null || cargo install --path .
echo "Selesai. Pastikan \$PREFIX/bin / ~/.cargo/bin ada di PATH, lalu jalankan: zvx"
