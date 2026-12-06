#!/usr/bin/env python3
# zvx: Tampilkan tanggal dan waktu sekarang (lokal)
import datetime
import json
import sys

json.load(sys.stdin)  # input tidak dipakai, tetapi tetap dibaca
now = datetime.datetime.now().astimezone()
print(now.strftime("%A, %d %B %Y — %H:%M:%S %Z"))
