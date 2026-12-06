#!/usr/bin/env python3
# zvx: Ringkas jawaban terakhir jadi poin-poin
# zvx-args: [jumlah poin]
"""Command kustom ZVX: membaca JSON dari stdin, menulis hasil ke stdout.

Hasil bisa teks biasa (tampil sebagai pesan sistem) atau JSON:
  {"action": "message" | "prompt" | "insert", "text": "..."}
"""
import json
import sys

data = json.load(sys.stdin)
last = data.get("last_answer", "").strip()
if not last:
    print("Belum ada jawaban untuk diringkas.")
    sys.exit(0)

n = data.get("args", "").strip()
n = int(n) if n.isdigit() and 1 <= int(n) <= 20 else 3
print(json.dumps({
    "action": "prompt",
    "text": f"Ringkas jawaban kamu sebelumnya menjadi {n} poin singkat:\n\n{last}",
}))
