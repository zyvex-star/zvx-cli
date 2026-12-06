# Uji agen di TUI sungguhan (pty): butuh `pip install pyte`. Jalankan: python3 scripts/pty_agent.py 90 34
import os, pty, sys, time, select, fcntl, termios, struct, json, threading, tempfile, signal, re, glob
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import pyte

BIN = os.environ.get("ZVX_BIN", os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "target", "debug", "zvx"))
posts = []

def sse_wrap(h, chunks):
    h.send_response(200); h.send_header("Content-Type", "text/event-stream"); h.end_headers()
    for c in chunks:
        h.wfile.write(("data: " + (c if isinstance(c, str) else json.dumps(c)) + "\n\n").encode()); h.wfile.flush(); time.sleep(0.05)

class H(BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        b = json.dumps({"data": [{"id": "model-a"}]}).encode()
        self.send_response(200); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0)))); posts.append(body)
        msgs = body["messages"]
        if msgs[-1]["role"] == "tool":
            r = msgs[-1]["content"]
            sse_wrap(self, [{"choices": [{"delta": {"content": "Selesai: " + r[:40]}}]}, "[DONE]"])
        else:
            m = re.search(r"folder (\S+)", msgs[-1]["content"]); path = m.group(1) if m else "x"
            args = json.dumps({"path": path})
            sse_wrap(self, [
                {"choices": [{"delta": {"content": "Baik, saya buat. "}}]},
                {"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_" + path.replace("/", "_"), "function": {"name": "make_dir", "arguments": args[:8]}}]}}]},
                {"choices": [{"delta": {"tool_calls": [{"index": 0, "function": {"arguments": args[8:]}}]}}]},
                "[DONE]"])

srv = ThreadingHTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
port = srv.server_address[1]
tmp = tempfile.mkdtemp(); cfg, data, work = (os.path.join(tmp, d) for d in ("c", "d", "w"))
for d in (cfg, data, work): os.makedirs(d)
open(os.path.join(cfg, "config.toml"), "w").write(f'default_provider = "uji"\ndefault_model = "model-a"\n\n[[provider]]\nid = "uji"\nname = "Server Uji"\nkind = "openai"\nbase_url = "http://127.0.0.1:{port}/v1"\nneeds_key = false\n')
COLS, ROWS = int(sys.argv[1]), int(sys.argv[2])

class Sess:
    def __init__(self, extra=()):
        self.screen = pyte.Screen(COLS, ROWS); self.stream = pyte.ByteStream(self.screen); self.raw = bytearray()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(work)
            os.environ.update({"ZVX_CONFIG_DIR": cfg, "ZVX_DATA_DIR": data, "TERM": "xterm-256color", "COLORTERM": "truecolor", "PATH": "/usr/bin:/bin"})
            os.execv(BIN, [BIN, *extra])
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", ROWS, COLS, 0, 0)); os.kill(self.pid, signal.SIGWINCH)
        # tunggu UI benar-benar tampil (mode raw aktif) sebelum menekan tombol; jangan andalkan jeda tetap
        end = time.time() + 20
        while time.time() < end and "perintah" not in self.txt():
            self.pump(0.1)
    def pump(self, t=0.5):
        end = time.time() + t
        while time.time() < end:
            r, _, _ = select.select([self.fd], [], [], 0.05)
            if r:
                try: b = os.read(self.fd, 65536)
                except OSError: return
                if not b: return
                self.raw.extend(b); self.stream.feed(b)
    def send(self, b, t=0.5): os.write(self.fd, b); self.pump(t)
    def txt(self): return "\n".join(l.rstrip() for l in self.screen.display)
    def wait_for(self, needle, t=6):
        end = time.time() + t
        while time.time() < end:
            if needle in self.txt(): return True
            self.pump(0.15)
        return needle in self.txt()

results = []
def check(name, cond, show=None):
    results.append(bool(cond)); print(("PASS " if cond else "FAIL ") + name)
    if not cond and show: print(show)

s = Sess()
s.send(b"tolong buat folder proyek-demo/sub", 0.3); s.send(b"\r", 0.2)
ok = s.wait_for("Izin diperlukan")
check("meminta izin sebelum membuat folder", ok and "Membuat folder proyek-demo/sub" in s.txt(), s.txt())
check("folder BELUM dibuat saat izin menunggu", not os.path.exists(os.path.join(work, "proyek-demo")))
print("\n----- layar saat meminta izin -----\n" + s.txt() + "\n-----------------------------------")
s.send(b"y", 0.3)
check("jawaban akhir tampil setelah tool selesai", s.wait_for("Selesai: Folder proyek-demo/sub dibuat."), s.txt())
check("folder benar-benar dibuat setelah diizinkan", os.path.isdir(os.path.join(work, "proyek-demo", "sub")))
check("baris tool ditandai berhasil", "⚙ Membuat folder proyek-demo/sub" in s.txt() and "✓" in s.txt())
last = posts[-1]["messages"]
check("hasil tool dikirim balik ke model (role=tool)", last[-1]["role"] == "tool" and any(m.get("tool_calls") for m in last))
check("permintaan menyertakan daftar tool", len(posts[0].get("tools", [])) == 7 and "Folder kerja" in posts[0]["messages"][0]["content"])

s.send(b"tolong buat folder rahasia", 0.3); s.send(b"\r", 0.2)
s.wait_for("Izin diperlukan")
s.send(b"n", 0.3)
check("menolak: model diberi tahu dan menjawab", s.wait_for("Selesai: Ditolak oleh pengguna."), s.txt())
check("menolak: folder tidak dibuat", not os.path.exists(os.path.join(work, "rahasia")))
check("menolak: ditandai ditolak", "⊘ ditolak" in s.txt())

s.send(b"/inf", 0.3); s.send(b"\r", 0.5)
check("/info menampilkan id sesi dan perintah lanjut", "zvx -s" in s.txt() and "make_dir=tanya dulu" in s.txt())
s.send(b"\x03", 0.8)
t0 = time.time()
while time.time() - t0 < 5:
    try:
        wp, _ = os.waitpid(s.pid, os.WNOHANG)
    except ChildProcessError:
        wp = 1
    if wp: break
    s.pump(0.1)
tail = bytes(s.raw).split(b"\x1b[?1049l")[-1].decode("utf-8", "replace")
tail_plain = re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", tail)
print("\n----- keluaran setelah Ctrl+C -----\n" + tail_plain.strip() + "\n-----------------------------------")
check("Ctrl+C menampilkan sesi dan cara melanjutkan", "Sesi" in tail_plain and "Lanjutkan" in tail_plain and "zvx -s " in tail_plain)

sid = re.search(r"zvx -s (\S+)", tail_plain).group(1)
files = glob.glob(os.path.join(data, "sessions", "*.json"))
sess = json.load(open(files[0]))
check("sesi tersimpan lengkap dengan tool & hasil", sum(1 for m in sess["messages"] if m["role"] == "tool") == 2 and sess["id"] == sid)

s2 = Sess(["-s", sid[:10]])
check("melanjutkan sesi (-s) memulihkan baris tool", "⚙ Membuat folder proyek-demo/sub" in s2.txt() and "⊘ ditolak" in s2.txt(), s2.txt())
s2.send(b"\x03", 0.5)
print("\nRINGKASAN: %d/%d lolos" % (sum(results), len(results)))
