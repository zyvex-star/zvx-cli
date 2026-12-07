# Merilis ZVX: GitHub Release → npm → PyPI

Urutannya penting: **GitHub Release dulu**, karena paket npm mengunduh biner dari Release saat `zvx` pertama kali dijalankan (paket sengaja tanpa skrip `postinstall`, karena npm versi baru memblokirnya secara bawaan dan menampilkan peringatan).

## 0. Sekali saja
- Akun: github.com, npmjs.com, pypi.org (aktifkan 2FA di ketiganya).
- Nama paket (`zvx-cli`) sudah dicek bebas di npm dan PyPI pada saat dokumen ini ditulis; cek lagi sebelum rilis pertama.
- Token:
  - **npm**: npmjs.com → Access Tokens → *Granular/Automation* (hak publish).
  - **PyPI**: pypi.org → Account settings → API tokens (untuk rilis pertama pilih *Entire account*, setelah itu buat token khusus proyek `zvx-cli`).
- Di Termux: `pkg install git gh nodejs rust clang python` lalu `gh auth login`.
- Ganti `zyvex-star/zvx-cli` di `Cargo.toml`, `pyproject.toml`, `npm/package.json`, `npm/lib/fetch-binary.js` bila nama repo/akun GitHub-mu berbeda.

## 1. Siapkan versi
Ada dua nomor versi di `npm/package.json`:
- `binaryVersion` — harus **sama** dengan `version` di `Cargo.toml` (versi biner di GitHub Release).
- `version` — versi paket npm. Naikkan sendiri bila hanya pembungkusnya yang berubah (mis. 0.2.0 → 0.2.1) tanpa biner baru.

Rilis biner baru: naikkan `Cargo.toml` **dan** `binaryVersion` (juga `version` npm).
```
sh scripts/release-check.sh        # harus mencetak "OK"
cargo test                         # opsional tapi disarankan
git add -A && git commit -m "rilis vX.Y.Z" && git push
```

## 2. GitHub Release + biner
```
sh scripts/release-assets.sh       # menghasilkan dist-assets/zvx-android-arm64 + .sha256 (di Termux)
git tag -a vX.Y.Z -m "ZVX vX.Y.Z" && git push origin vX.Y.Z
gh release create vX.Y.Z --title "ZVX vX.Y.Z" --notes "catatan rilis"
gh release upload vX.Y.Z dist-assets/zvx-android-arm64 dist-assets/zvx-android-arm64.sha256 --clobber
```
Nama berkas **harus persis** `zvx-android-arm64`, `zvx-linux-x86_64`, `zvx-linux-arm64` (+ `.sha256`) — itu yang dicari paket npm.
Setiap platform dibangun **di platform itu** (HP → android-arm64; PC Linux → linux-x86_64; mesin Linux ARM → linux-arm64).
Platform yang berkasnya belum diunggah akan gagal saat `zvx` pertama dijalankan dengan pesan 404 yang jelas.

## 3. npm
```
cd npm
npm login                          # atau: npm config set //registry.npmjs.org/:_authToken=TOKEN
npm pack --dry-run                 # periksa isi: 5 berkas, ±3 kB
npm publish                        # tambah --otp=123456 bila 2FA meminta
```
npm kini punya *staged publishing*: bila publish masuk antrean (paket baru menampilkan versi pengganti `0.0.0-stage`), setujui dengan
`npm stage list` lalu `npm stage approve <stage-id>` (butuh npm ≥ 11.15 dan kode 2FA). Cek hasilnya dengan `npm view zvx-cli version`.

Uji dari tempat bersih: `npm install -g zvx-cli && zvx --version`. Saat `zvx` pertama kali dijalankan ia mengunduh biner (sekali) dan memverifikasi checksum.
Bila `which -a zvx` menampilkan dua lokasi, yang di `~/.cargo/bin` (dari `cargo install`) menutupi versi npm; hapus dengan `cargo uninstall zvx` bila ingin memakai versi npm.

## 4. PyPI
```
pkg install maturin                # atau: pip install maturin  (lebih lama; mengompilasi)
maturin sdist -o dist              # menghasilkan dist/zvx_cli-X.Y.Z.tar.gz
export MATURIN_PYPI_TOKEN=pypi-AgEI...        # jangan di-commit
maturin upload dist/zvx_cli-X.Y.Z.tar.gz
```
- Latihan dulu di TestPyPI: `maturin upload --repository testpypi dist/*` (butuh akun & token terpisah di test.pypi.org).
- Dari HP hanya **sdist** (kode sumber) yang bisa dibuat: pengguna `pip install zvx-cli` akan mengompilasi dengan Rust di mesin mereka (±2,5 menit di PC; lebih lama di HP; butuh `rust` dan `clang`).
- Wheel biner siap pakai untuk PyPI harus dibangun di lingkungan *manylinux* (biasanya lewat GitHub Actions + `PyO3/maturin-action`). Wheel hasil build biasa di mesin sendiri bertag spesifik mesin (mis. `manylinux_2_39`) dan hanya cocok di distro yang sangat baru.

## 5. Aturan penting
- Versi yang sudah terbit **tidak bisa ditimpa** di npm maupun PyPI. Salah rilis → naikkan versi (mis. 0.2.1).
- Jangan pernah meng-commit token. Simpan di variabel lingkungan.
- Setelah rilis: `git status` harus bersih, dan `README` di repo menjadi halaman utama di npm/PyPI.

## Yang sudah diuji vs belum
| | Status |
|---|---|
| `maturin sdist` → isi sdist, `pip install` dari sdist di venv bersih, `zvx` jalan | diuji (Linux x86_64) |
| `twine check` untuk sdist dan wheel | lolos |
| `npm pack`; pasang paket dengan server rilis tiruan; checksum salah / platform tak didukung / 404 / postinstall diblokir | diuji |
| TUI berjalan lewat pembungkus npm (14 skenario) | lolos |
| Paket 0.2.0 dari registry npm sungguhan: terpasang, biner Android terunduh dari GitHub Release + checksum OK | diuji (tanpa menjalankan biner ARM di sandbox x86) |
| `maturin upload` ke PyPI | **belum** (butuh akun & token milikmu) |
| Pemasangan npm/pip di Termux | **belum** diuji di perangkat |
