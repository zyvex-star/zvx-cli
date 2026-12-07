#!/bin/sh
# Pastikan versi Cargo.toml, npm/package.json, dan tag git konsisten sebelum rilis.
set -e
cd "$(dirname "$0")/.."
C=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
N=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' npm/package.json | head -1)
echo "Cargo.toml     : $C"
echo "npm/package.json: $N"
if [ "$C" != "$N" ]; then echo "TIDAK SAMA — samakan dulu sebelum rilis"; exit 1; fi
if git rev-parse "v$C" >/dev/null 2>&1; then echo "tag v$C sudah ada (naikkan versi untuk rilis baru)"; else echo "tag v$C belum ada → siap dibuat"; fi
echo "OK: versi $C konsisten"
