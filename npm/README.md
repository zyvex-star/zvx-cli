# zvx-cli

ZVX AI CLI — terminal AI untuk semua provider (OpenAI-compatible, Anthropic, Gemini), dengan mode agen yang selalu meminta izin.

```bash
npm install -g zvx-cli
zvx            # layar interaktif; ketik /connect lalu /models
zvx ask "apa itu ownership di Rust?"
```

Paket ini hanya pembungkus: saat `zvx` **pertama kali dijalankan** ia mengunduh biner dari GitHub Release dan memverifikasi checksum SHA-256 (sekali saja). Tidak ada skrip postinstall, jadi tidak ada peringatan izin skrip.
Platform: Linux x64/arm64 dan Android (Termux) arm64. macOS dan Windows: coming soon.

Dokumentasi lengkap: https://github.com/zyvex-star/zvx-cli
