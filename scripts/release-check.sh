#!/bin/sh
# Pastikan versi konsisten sebelum rilis:
#  - Cargo.toml (biner Rust) harus sama dengan "binaryVersion" di npm/package.json
#  - versi paket npm boleh lebih baru (perubahan pembungkus saja tanpa biner baru)
set -e
cd "$(dirname "$0")/.."
C=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
N=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' npm/package.json | head -1)
B=$(sed -n 's/.*"binaryVersion": *"\([^"]*\)".*/\1/p' npm/package.json | head -1)
echo "Cargo.toml (biner)       : $C"
echo "npm binaryVersion        : $B"
echo "npm version (pembungkus) : $N"
if [ "$C" != "$B" ]; then echo "TIDAK SAMA: binaryVersion harus = versi Cargo.toml"; exit 1; fi
if git rev-parse "v$C" >/dev/null 2>&1; then echo "tag v$C sudah ada"; else echo "tag v$C belum ada → buat tag dan Release dulu"; fi
echo "OK"
