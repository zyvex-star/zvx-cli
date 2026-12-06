# Uji asap TUI di terminal virtual (pty): butuh `pip install pyte`. Jalankan: python3 scripts/pty_smoke.py 90 30
import os, pty, sys, time, select, fcntl, termios, struct, json, threading, tempfile, signal
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import pyte

BIN = os.environ.get("ZVX_BIN", os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target", "debug", "zvx"))
mode = {"fail": False}
seen = []
class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        body = json.dumps({"data": [{"id": "model-a"}]}).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_POST(self):
        n = int(self.headers.get("Content-Length", 0)); seen.append(json.loads(self.rfile.read(n)))
        if mode["fail"]:
            body = b'{"error":{"message":"kuota habis"}}'
            self.send_response(429); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body); return
        self.send_response(200); self.send_header("Content-Type", "text/event-stream"); self.end_headers()
        try:
            for i in range(60):
                self.wfile.write(("data: " + json.dumps({"choices": [{"delta": {"content": f"kata{i} "}}]}) + "\n\n").encode()); self.wfile.flush(); time.sleep(0.1)
            self.wfile.write(b"data: [DONE]\n\n"); self.wfile.flush()
        except Exception: pass
srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
port = srv.server_address[1]
tmp = tempfile.mkdtemp(); cfg, data = os.path.join(tmp, "c"), os.path.join(tmp, "d"); os.makedirs(cfg)
open(os.path.join(cfg, "config.toml"), "w").write(f'default_provider = "uji"\ndefault_model = "model-a"\n\n[[provider]]\nid = "uji"\nname = "Server Uji"\nkind = "openai"\nbase_url = "http://127.0.0.1:{port}/v1"\nneeds_key = false\n')
COLS, ROWS = int(sys.argv[1]), int(sys.argv[2])
screen = pyte.Screen(COLS, ROWS); stream = pyte.ByteStream(screen)
pid, fd = pty.fork()
if pid == 0:
    os.environ.update({"ZVX_CONFIG_DIR": cfg, "ZVX_DATA_DIR": data, "TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"}); os.execv(BIN, [BIN])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0)); os.kill(pid, signal.SIGWINCH)
raw = bytearray()
def pump(t=0.6):
    end = time.time() + t
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try: b = os.read(fd, 65536)
            except OSError: return
            if not b: return
            raw.extend(b); stream.feed(b)
def send(b, t=0.5): os.write(fd, b); pump(t)
def txt(): return "\n".join(l.rstrip() for l in screen.display)
def show(title):
    print(f"\n===== {title} ({COLS}x{ROWS}) ====="); print("\n".join(l.rstrip() for l in screen.display if l.strip() or True).rstrip())
def check(name, cond): print(("PASS " if cond else "FAIL ") + name); return cond

end = time.time() + 20
while time.time() < end and "perintah" not in txt():
    pump(0.1)
ok = []
# Alt+Enter = baris baru; Enter = kirim
send(b"baris satu", 0.3); send(b"\x1b\r", 0.3); send(b"baris dua", 0.3)
ok.append(check("Alt+Enter membuat baris baru di kotak input", "baris satu" in txt() and "baris dua" in txt()))
# kirim lalu hentikan dengan Esc di tengah streaming
send(b"\r", 1.2)
ok.append(check("jawaban mulai mengalir (streaming)", "kata0" in txt() and "Menjawab" in txt()))
send(b"\x1b", 0.6)
t = txt()
ok.append(check("Esc menghentikan jawaban dan menyimpan bagian yang sudah ada", "Jawaban dihentikan" in t and "kata0" in t and "Menjawab" not in t))
# /rename
send(b"/rename Judul Uji Saya", 0.3); send(b"\r", 0.5)
ok.append(check("/rename mengganti judul di header", "Judul Uji Saya" in txt().splitlines()[0]))
# /copy → metode tersedia? OSC52 fallback
before = len(raw); send(b"/copy", 0.3); send(b"\r", 0.6)
ok.append(check("/copy memberi umpan balik", "Disalin" in txt() or "clipboard" in txt().lower()))
ok.append(check("/copy memakai OSC 52 saat tak ada alat clipboard", b"\x1b]52;c;" in bytes(raw[before:])))
# /new lalu /sessions → lanjutkan yang tadi
send(b"/new", 0.3); send(b"\r", 0.5)
ok.append(check("/new kembali ke beranda", "Terminal AI untuk semua provider" in txt() or "ZVX AI CLI" in txt() or "█" in txt()))
send(b"/sess", 0.3); send(b"\r", 0.6)
ok.append(check("/sessions menampilkan riwayat tersimpan", "Riwayat percakapan" in txt() and "Judul Uji Saya" in txt()))
send(b"\r", 0.6)
ok.append(check("memilih sesi memuat percakapan lama", "baris satu" in txt() and "kata0" in txt()))
# galat server → prompt dikembalikan
mode["fail"] = True
send(b"/new", 0.3); send(b"\r", 0.4)
send(b"pertanyaan gagal", 0.3); send(b"\r", 1.2)
t = txt()
ok.append(check("galat 429 ditampilkan dengan saran", "Galat" in t and "429" in t))
ok.append(check("teks yang gagal dikembalikan ke kotak input", "pertanyaan gagal" in t))
show("akhir: galat server")
send(b"\x03", 1.0)
print("\nRINGKASAN: %d/%d lolos" % (sum(ok), len(ok)))
