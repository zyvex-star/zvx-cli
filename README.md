# ZVX AI CLI

Terminal AI untuk semua provider. Ditulis dengan **Rust** (inti, TUI, provider) dan **Python** (command kustom).
Tanpa login, tanpa web, tanpa server: kunci API kamu sendiri, riwayat tersimpan lokal.
**Mode agen:** ZVX bisa membuat folder/file dan menjalankan perintah — tetapi selalu **meminta izin** dulu.

```
 █████ █   █ █   █      ███  █████      ████ █     █████
    █  █   █  █ █      █   █   █       █     █       █
   █   █   █   █       █████   █       █     █       █
  █     █ █   █ █      █   █   █       █     █       █
 █████   █   █   █     █   █ █████      ████ █████ █████
```

## Pasang

**Termux (Android, ARM64)** — *belum diuji di perangkat oleh pembuat; lihat "Batasan"*
```bash
pkg install rust clang python git
cd zvx-cli && cargo install --path .     # atau: sh scripts/termux-install.sh
zvx
```

**Linux**
```bash
# butuh Rust ≥ 1.80 (rustup.rs) dan python3 untuk command kustom
cargo install --path .
zvx
```
macOS dan Windows: *coming soon*.

HTTPS memakai `rustls` dengan sertifikat bawaan, jadi **tidak butuh OpenSSL** (mengurangi risiko gagal build di Termux). Biner rilis ±5 MB.

Setelah dirilis, tersedia juga lewat `npm install -g zvx-cli` dan `pip install zvx-cli` — langkah merilisnya ada di [RELEASING.md](RELEASING.md).

## Mulai cepat

```bash
zvx                 # buka layar interaktif
# di dalam layar: ketik /connect → pilih provider → tempel kunci → pilih model
```
Atau tanpa layar:
```bash
zvx auth set openai                  # kunci dibaca dari stdin, tidak ditampilkan
zvx models -p openai                 # daftar model, diambil langsung dari provider
zvx ask -m openai/gpt-4o "apa itu ownership di Rust?"
cat error.log | zvx ask "jelaskan penyebabnya"     # pipe
zvx ask -c "lanjutkan jawabanmu"     # lanjut dari percakapan terakhir
```

## Palet "/" (semua command)

Ketik `/` dan semua command muncul; daftar menyempit saat kamu mengetik. `↑↓` pilih, `Enter` jalankan, `Tab` lengkapi, `Esc` tutup.

| Command (alias) | Fungsi |
|---|---|
| `/help` | bantuan dan semua tombol |
| `/new` | percakapan baru |
| `/sessions` (`/resume`, `/continue`) | lihat dan lanjutkan riwayat |
| `/rename <judul>` | ganti nama percakapan |
| `/delete` | hapus percakapan (dengan konfirmasi) |
| `/models` | ganti model (daftar diambil live; bisa ketik ID manual) |
| `/connect` | tambah provider + kunci API (termasuk URL kustom) |
| `/disconnect` | hapus kunci API yang tersimpan di `auth.toml` |
| `/providers` | pilih provider aktif |
| `/copy [kode]` | salin jawaban terakhir / blok kode terakhir |
| `/clear` | kosongkan isi percakapan (dengan konfirmasi) |
| `/undo` · `/redo` | batalkan / pulihkan pesan terakhir (**file yang sudah diubah tidak dikembalikan**) |
| `/retry` | minta jawaban baru untuk pesan terakhir |
| `/compact` (`/summarize`) | ringkas percakapan agar konteks pendek |
| `/export` | simpan percakapan ke `zvx-<id>.md` di folder kerja |
| `/info` (`/status`) | info sesi, model, izin, folder kerja, cara melanjutkan |
| `/details` | tampilkan/sembunyikan hasil tool |
| `/theme` | tema warna: teal, biru, hijau, ungu, oranye, mono |
| `/tools` | aktif/nonaktifkan kemampuan agen |
| `/permissions` (`/izin`) | atur izin tiap tool: otomatis / tanya dulu / tolak |
| `/pwd` | tampilkan folder kerja |
| `/exit` (`/quit`, `/q`) | keluar |
| `/nama-kustom` | skrip Python milikmu (lihat bawah) |

Saat keluar (`Ctrl+C` atau `/exit`) ZVX menampilkan sesi dan cara melanjutkannya, seperti opencode:
```
  Sesi       Belajar ownership Rust
  Lanjutkan  zvx -s 19a3f2c8e41b07d2
  Terakhir   zvx -c
```

## Mode agen (tool) dan izin

Minta saja: *"buat folder proyek/baru lalu isi README.md"*. Model memakai tool; setiap aksi yang **mengubah sesuatu** menampilkan permintaan izin:

```
╭ Izin diperlukan ─────────────────────────────╮
│ Folder kerja: /home/kamu/proyek              │
│ Membuat folder src/baru                      │
│ [y] Izinkan sekali                           │
│ [a] Selalu izinkan make_dir (sesi ini)       │
│ [n] Tolak (Esc)                              │
╰──────────────────────────────────────────────╯
```

| Tool | Fungsi | Izin bawaan |
|---|---|---|
| `list_dir`, `read_file` | lihat folder, baca file | otomatis |
| `make_dir`, `write_file`, `edit_file` | buat folder, tulis/timpa file, ubah file | tanya dulu |
| `delete_path` | hapus file/folder | tanya dulu |
| `run_command` | perintah shell (maks. 60 dtk) | tanya dulu — **selalu**, tanpa opsi "selalu" |

Pengamanan:
- Semua path **dikurung di folder kerja** (folder tempat `zvx` dijalankan). `../`, path absolut di luar folder, dan symlink yang keluar folder ditolak walau sudah diizinkan.
- Folder `.git` tidak bisa diubah lewat tool, dan folder konfigurasi ZVX (berisi kunci API) tidak bisa dibaca/ditulis oleh tool.
- Menolak (`n`/`Esc`) tidak menghentikan percakapan: model diberi tahu dan boleh menjawab. `Esc`/`Ctrl+C` saat berjalan membatalkan sisa aksi dan riwayat tetap valid.
- Batas 12 putaran tool per pesan agar tidak berputar tanpa henti.
- Atur lewat `/permissions` atau `config.toml`:
  ```toml
  [permission]
  make_dir = "allow"      # allow | ask | deny
  delete_path = "deny"
  ```
  `tools = false` di `config.toml` (atau `/tools`) mematikan seluruh mode agen.
- **`run_command` berjalan dengan izin akunmu dan environment-mu** (termasuk variabel kunci API). Baca perintahnya sebelum menekan `y`.
- `zvx ask` (non-interaktif) **tidak** memakai tool karena tidak ada tempat meminta izin.

## Tombol

`Enter` kirim · `Alt+Enter` (atau `Ctrl+J`) baris baru · `Esc` hentikan jawaban / tutup palet · `y` `a` `n` saat diminta izin · `PgUp/PgDn` gulir · `Ctrl+W` hapus kata · `Ctrl+U` hapus baris · `Ctrl+C` keluar.
Menempel (paste) teks multibaris didukung. Alt+Enter dipilih karena `Shift+Enter` sering tidak terbaca di Termux.

## Provider

Satu adapter **kompatibel OpenAI** menutup sebagian besar provider; ditambah adapter **native** Anthropic dan Gemini.

| ID | Jenis | Variabel lingkungan |
|---|---|---|
| `openai` | openai | `OPENAI_API_KEY` |
| `anthropic` | anthropic (native) | `ANTHROPIC_API_KEY` |
| `gemini` | gemini (native) | `GEMINI_API_KEY` / `GOOGLE_API_KEY` |
| `openrouter` `groq` `together` `mistral` `deepseek` `xai` | openai | `<NAMA>_API_KEY` |
| `ollama` `lmstudio` | openai (lokal, tanpa kunci) | – |
| *(kustom)* | openai | `ZVX_<ID>_API_KEY` |

URL setiap preset ada di `src/presets.rs` dan bisa ditimpa lewat `config.toml`. **Nama model tidak ditulis tetap**: selalu diambil dari provider.

### config.toml (`zvx paths` menunjukkan lokasinya)
```toml
default_provider = "openai"
default_model = "gpt-4o"
system = "Jawab singkat dan dalam Bahasa Indonesia."   # opsional
max_tokens = 4096                                      # dipakai adapter yang mewajibkannya (Anthropic)
theme = "teal"                                         # teal | biru | hijau | ungu | oranye | mono
tools = true                                           # false = hanya mengobrol

[permission]                                           # allow | ask | deny per tool
make_dir = "ask"

[[provider]]                  # provider kustom, atau timpa preset dengan id yang sama
id = "kampus"
name = "Server Kampus"
kind = "openai"               # openai | anthropic | gemini
base_url = "http://10.0.0.5:8000/v1"
needs_key = false
```

### Kunci API
Urutan: **variabel lingkungan → `auth.toml`**. `/connect` dan `zvx auth set` menulis ke `~/.config/zvx/auth.toml` dengan izin `600`. Kunci tidak pernah ditampilkan di layar (input disamarkan), tidak ditulis ke log, dan disensor bila muncul di pesan galat dari provider.

## Command kustom (Python)

Taruh skrip `.py` di `~/.config/zvx/commands/` — otomatis muncul di palet. Contoh siap pakai: `zvx commands init` (menulis `/ringkas`, `/waktu`, `/statistik`).

```python
#!/usr/bin/env python3
# zvx: Deskripsi singkat yang tampil di palet
# zvx-args: <petunjuk argumen>        (opsional)
import json, sys
data = json.load(sys.stdin)   # {"args","provider","model","last_answer","session":{"id","title","messages":[{role,content}]}}
print("teks biasa → tampil sebagai pesan sistem")
# atau: print(json.dumps({"action": "prompt", "text": "…"}))   # kirim sebagai pertanyaan ke model
#       print(json.dumps({"action": "insert", "text": "…"}))   # taruh di kotak input
```
Hanya pustaka standar Python (tanpa `pip`). Batas waktu 30 detik. **Skrip berjalan dengan izin kamu** — jangan taruh skrip yang tidak kamu percaya di folder itu.

## Data

| | Lokasi |
|---|---|
| Pengaturan | `~/.config/zvx/config.toml` |
| Kunci | `~/.config/zvx/auth.toml` (600) |
| Command kustom | `~/.config/zvx/commands/` |
| Riwayat | `~/.local/share/zvx/sessions/<id>.json` (1 berkas per sesi) |

Dapat dialihkan lewat `ZVX_CONFIG_DIR` dan `ZVX_DATA_DIR`.

## Arsitektur

```
src/provider/   openai.rs · anthropic.rs · gemini.rs · sse.rs   (streaming, galat ramah, daftar model)
src/tui/        app.rs (state & logika) · ui.rs (gambar) · markdown.rs · input.rs · banner.rs · theme.rs
src/            config.rs · presets.rs · session.rs · commands.rs · tools.rs (agen + izin) · clipboard.rs · main.rs (CLI)
python/commands contoh command kustom
tests/e2e.rs    uji biner melawan server HTTP palsu + Python asli
scripts/        pty_smoke.py (uji TUI di terminal virtual) · termux-install.sh
```

## Pengujian

```bash
cargo test                       # 96 tes unit + 15 tes end-to-end (server HTTP palsu + Python asli)
cargo clippy --all-targets
pip install pyte
python3 scripts/pty_smoke.py 90 30   # TUI sungguhan di pty: 11 skenario
python3 scripts/pty_agent.py 90 34   # agen: izin → setuju/tolak → hasil → keluar → lanjut sesi (14 pemeriksaan)
```

## Batasan (jujur)

- **Kompilasi di Termux (ARM64) sudah dikonfirmasi pengguna untuk versi 0.1.0**; fitur agen (v0.2) diuji di Linux x86_64 saja (96 + 15 tes dan skenario pty), belum di perangkat.
- **Belum dipanggil ke API provider sungguhan oleh pembuat** (tidak ada kunci di lingkungan pengembangan). Format permintaan/respons — termasuk tool-calling OpenAI/Anthropic/Gemini — diuji melawan server palsu yang meniru kontrak publiknya. Tidak semua model/provider mendukung function calling; bila model tidak mendukung, matikan dengan `/tools`. Pengiriman balik `thoughtSignature` Gemini ditulis sesuai dokumentasi tetapi belum dicoba ke API asli.
- `/undo` hanya membatalkan **pesan**, tidak mengembalikan file yang sudah diubah tool.
- Tanpa pewarnaan sintaks di blok kode, tanpa tool-use/agent, tanpa gambar/lampiran, tanpa pencarian teks di riwayat (hanya judul).
- Terminal tanpa dukungan truecolor memakai warna 16; `NO_COLOR` mematikan warna.
- Jawaban Anthropic dibatasi `max_tokens` (bawaan 4096) karena API-nya mewajibkan.
