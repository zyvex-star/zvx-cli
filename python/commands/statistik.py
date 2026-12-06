#!/usr/bin/env python3
# zvx: Statistik singkat percakapan ini (jumlah pesan, kata, karakter)
import json
import sys

data = json.load(sys.stdin)
msgs = data["session"]["messages"]
users = [m for m in msgs if m["role"] == "user"]
bots = [m for m in msgs if m["role"] == "assistant"]
words = sum(len(m["content"].split()) for m in msgs)
chars = sum(len(m["content"]) for m in msgs)
print(
    f"Sesi: {data['session']['title']}\n"
    f"Pesan kamu: {len(users)} · jawaban: {len(bots)}\n"
    f"Total: {words} kata, {chars} karakter\n"
    f"Model: {data.get('provider') or '-'}/{data.get('model') or '-'}"
)
