//! Uji ujung-ke-ujung: biner `zvx` melawan server HTTP palsu (OpenAI/Anthropic/Gemini) + skrip Python asli.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    headers: String,
    body: String,
}

struct Mock {
    base: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

type Handler = dyn Fn(&Seen) -> (u16, &'static str, Vec<Vec<u8>>) + Send + Sync + 'static;

fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let len = head
        .lines()
        .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
        .unwrap_or(0);
    while buf.len() < header_end + len {
        let n = stream.read(&mut tmp).ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let path = head.lines().next()?.split_whitespace().nth(1)?.to_string();
    Some(Seen { path, headers: head.to_lowercase(), body: String::from_utf8_lossy(&buf[header_end..]).to_string() })
}

fn mock(handler: Box<Handler>) -> Mock {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let handler: Arc<Handler> = Arc::from(handler);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let (seen, handler) = (seen2.clone(), handler.clone());
            thread::spawn(move || {
                let Some(req) = read_request(&mut stream) else { return };
                seen.lock().unwrap().push(req.clone());
                let (status, ctype, chunks) = handler(&req);
                let head = format!("HTTP/1.1 {status} X\r\nContent-Type: {ctype}\r\nConnection: close\r\n\r\n");
                let _ = stream.write_all(head.as_bytes());
                for c in chunks {
                    let _ = stream.write_all(&c);
                    let _ = stream.flush();
                    thread::sleep(Duration::from_millis(15));
                }
            });
        }
    });
    Mock { base, seen }
}

struct Env {
    cfg: tempfile::TempDir,
    data: tempfile::TempDir,
}

fn env_with_provider(id: &str, kind: &str, base: &str, key: Option<&str>) -> Env {
    let env = Env { cfg: tempfile::tempdir().unwrap(), data: tempfile::tempdir().unwrap() };
    std::fs::write(
        env.cfg.path().join("config.toml"),
        format!("default_provider = \"{id}\"\ndefault_model = \"m1\"\n\n[[provider]]\nid = \"{id}\"\nname = \"Uji\"\nkind = \"{kind}\"\nbase_url = \"{base}\"\nneeds_key = {}\n", key.is_some()),
    )
    .unwrap();
    if let Some(k) = key {
        std::fs::write(env.cfg.path().join("auth.toml"), format!("[keys]\n{id} = \"{k}\"\n")).unwrap();
    }
    env
}

fn zvx(env: &Env) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_zvx"));
    c.env("ZVX_CONFIG_DIR", env.cfg.path()).env("ZVX_DATA_DIR", env.data.path()).env("NO_COLOR", "1");
    for v in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"] {
        c.env_remove(v);
    }
    c
}

fn sse(parts: &[&str]) -> Vec<Vec<u8>> {
    parts.iter().map(|p| p.as_bytes().to_vec()).collect()
}

fn openai_stream() -> Vec<Vec<u8>> {
    // sengaja dipotong di tengah event dan di tengah karakter UTF-8 ("é" = 2 byte)
    let mut v = Vec::new();
    v.push(b"data: {\"choices\":[{\"delta\":{\"role\":\"assistant\"}}]}\n\n".to_vec());
    v.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"Halo, ini ja".to_vec());
    v.push(b"waban dari serv".to_vec());
    let full = "er palsu \u{e9} \u{1f600}";
    let ev = format!("\"}}}}]}}\n\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"{full}\"}}}}]}}\n\ndata: [DONE]\n\n");
    let bytes = ev.into_bytes();
    let cut = bytes.iter().position(|&b| b == 0xC3).unwrap() + 1; // belah "é"
    v.push(bytes[..cut].to_vec());
    v.push(bytes[cut..].to_vec());
    v
}

#[test]
fn ask_streams_openai_compatible_and_saves_session() {
    let m = mock(Box::new(|_| (200, "text/event-stream", openai_stream())));
    let env = env_with_provider("uji", "openai", &format!("{}/v1", m.base), Some("sk-uji-rahasia-9999"));
    let out = zvx(&env).args(["ask", "Halo", "dunia"]).output().unwrap();
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Halo, ini jawaban dari server palsu \u{e9} \u{1f600}\n");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("sk-uji-rahasia-9999"));

    let seen = m.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert!(seen[0].headers.contains("authorization: bearer sk-uji-rahasia-9999"));
    assert!(seen[0].body.contains("\"stream\":true") && seen[0].body.contains("Halo dunia"));
    drop(seen);

    let list = zvx(&env).arg("sessions").output().unwrap();
    assert!(String::from_utf8_lossy(&list.stdout).contains("Halo dunia"));
}

#[test]
fn ask_combines_argument_with_piped_stdin_and_continue_keeps_history() {
    let m = mock(Box::new(|_| (200, "text/event-stream", sse(&["data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n"]))));
    let env = env_with_provider("uji", "openai", &format!("{}/v1", m.base), Some("kunci-uji-123456"));
    let mut child = zvx(&env).args(["ask", "jelaskan log ini"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"ERROR: disk penuh\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    {
        let seen = m.seen.lock().unwrap();
        assert!(seen[0].body.contains("jelaskan log ini\\n\\nERROR: disk penuh"), "body: {}", seen[0].body);
    }
    let out = zvx(&env).args(["ask", "-c", "lanjutkan"]).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success());
    let seen = m.seen.lock().unwrap();
    let body = &seen[1].body;
    assert!(body.contains("ERROR: disk penuh") && body.contains("lanjutkan") && body.contains("\"assistant\""), "riwayat harus ikut: {body}");
}

#[test]
fn ask_reports_http_errors_actionably_without_leaking_key() {
    let m = mock(Box::new(|_| (401, "application/json", sse(&["{\"error\":{\"message\":\"Incorrect API key: kunci-bocor-123456\"}}"]))));
    let env = env_with_provider("uji", "openai", &format!("{}/v1", m.base), Some("kunci-bocor-123456"));
    let out = zvx(&env).args(["ask", "x"]).stdin(Stdio::null()).output().unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("401") && err.contains("zvx auth set"), "{err}");
    assert!(!err.contains("kunci-bocor-123456"), "kunci tidak boleh bocor: {err}");
    let list = zvx(&env).arg("sessions").output().unwrap();
    assert!(String::from_utf8_lossy(&list.stdout).contains("Belum ada riwayat"), "tidak menyimpan sesi gagal");
}

#[test]
fn ask_without_prompt_or_key_fails_clearly() {
    let env = env_with_provider("uji", "openai", "http://127.0.0.1:9/v1", Some("k-uji-123456"));
    let out = zvx(&env).arg("ask").stdin(Stdio::null()).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("tidak ada pertanyaan"));
    let env2 = env_with_provider("uji", "openai", "http://127.0.0.1:9/v1", None);
    std::fs::write(env2.cfg.path().join("config.toml"), "default_provider = \"openai\"\ndefault_model = \"gpt\"\n").unwrap();
    let out = zvx(&env2).args(["ask", "halo"]).stdin(Stdio::null()).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("belum ada kunci API") && err.contains("zvx auth set openai"), "{err}");
}

#[test]
fn anthropic_adapter_uses_native_headers_and_events() {
    let m = mock(Box::new(|_| {
        (
            200,
            "text/event-stream",
            sse(&[
                "event: message_start\ndata: {\"type\":\"message_start\"}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Salam \"}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"Claude\"}}\n\n",
                "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
            ]),
        )
    }));
    let env = env_with_provider("anth", "anthropic", &format!("{}/v1", m.base), Some("ant-key-123456"));
    let out = zvx(&env).args(["ask", "--system", "Singkat saja", "hai"]).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Salam Claude\n");
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1/messages");
    assert!(seen[0].headers.contains("x-api-key: ant-key-123456") && seen[0].headers.contains("anthropic-version: 2023-06-01"));
    assert!(seen[0].body.contains("\"system\":\"Singkat saja\"") && seen[0].body.contains("\"max_tokens\""));
}

#[test]
fn gemini_adapter_uses_native_url_and_header() {
    let m = mock(Box::new(|_| {
        (
            200,
            "text/event-stream",
            sse(&[
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Halo \"}]}}]}\n\n",
                "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Gemini\"}]}}]}\n\n",
            ]),
        )
    }));
    let env = env_with_provider("gem", "gemini", &format!("{}/v1beta", m.base), Some("gem-key-123456"));
    let out = zvx(&env).args(["ask", "-m", "gem/gemini-x", "hai"]).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "Halo Gemini\n");
    let seen = m.seen.lock().unwrap();
    assert_eq!(seen[0].path, "/v1beta/models/gemini-x:streamGenerateContent?alt=sse");
    assert!(seen[0].headers.contains("x-goog-api-key: gem-key-123456"));
}

#[test]
fn models_are_fetched_live_for_each_kind() {
    let m = mock(Box::new(|r| match r.path.split('?').next().unwrap() {
        "/v1/models" => (200, "application/json", sse(&["{\"data\":[{\"id\":\"zeta\"},{\"id\":\"alfa\"}]}"])),
        "/v1beta/models" => (200, "application/json", sse(&["{\"models\":[{\"name\":\"models/g-pro\",\"supportedGenerationMethods\":[\"generateContent\"]},{\"name\":\"models/emb\",\"supportedGenerationMethods\":[\"embedContent\"]}]}"])),
        _ => (404, "application/json", sse(&["{}"])),
    }));
    let env = env_with_provider("uji", "openai", &format!("{}/v1", m.base), Some("k-123456"));
    let out = zvx(&env).arg("models").output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "alfa\nzeta\n");

    let env = env_with_provider("gem", "gemini", &format!("{}/v1beta", m.base), Some("k-123456"));
    let out = zvx(&env).arg("models").output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "g-pro\n");
}

#[test]
fn auth_commands_store_with_private_permissions_and_never_print_the_key() {
    let env = env_with_provider("uji", "openai", "http://127.0.0.1:9/v1", None);
    let mut child = zvx(&env).args(["auth", "set", "openai"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"sk-rahasia-abcdef\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("sk-rahasia-abcdef"));
    let auth = env.cfg.path().join("auth.toml");
    assert!(std::fs::read_to_string(&auth).unwrap().contains("sk-rahasia-abcdef"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&auth).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let list = zvx(&env).args(["auth", "list"]).output().unwrap();
    let text = String::from_utf8_lossy(&list.stdout);
    assert!(text.contains("openai") && text.contains("auth.toml") && !text.contains("sk-rahasia"));
    let rm = zvx(&env).args(["auth", "rm", "openai"]).output().unwrap();
    assert!(String::from_utf8_lossy(&rm.stdout).contains("dihapus"));
}

#[test]
fn interactive_screen_refuses_without_a_terminal() {
    let env = env_with_provider("uji", "openai", "http://127.0.0.1:9/v1", None);
    let out = zvx(&env).stdin(Stdio::null()).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("zvx ask"));
}

#[test]
fn python_custom_commands_run_for_real() {
    let have_python = Command::new("python3").arg("--version").output().is_ok();
    assert!(have_python, "python3 diperlukan untuk tes ini");
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        use zvx::commands::{run_custom, CustomInput, CustomOutput};
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("python/commands");
        let input = CustomInput {
            args: "5",
            provider: Some("openai"),
            model: Some("gpt-x"),
            session_id: "abc",
            title: "Judul uji",
            messages: vec![("user", "halo"), ("assistant", "Jawaban panjang tentang Rust.")],
        };
        match run_custom(&dir.join("ringkas.py"), &input).await.unwrap() {
            CustomOutput::Prompt(t) => assert!(t.contains("5 poin") && t.contains("Jawaban panjang tentang Rust.")),
            other => panic!("diharapkan Prompt, dapat {other:?}"),
        }
        match run_custom(&dir.join("statistik.py"), &input).await.unwrap() {
            CustomOutput::Message(t) => assert!(t.contains("Judul uji") && t.contains("openai/gpt-x") && t.contains("Pesan kamu: 1"), "{t}"),
            other => panic!("diharapkan Message, dapat {other:?}"),
        }
        match run_custom(&dir.join("waktu.py"), &input).await.unwrap() {
            CustomOutput::Message(t) => assert!(!t.trim().is_empty()),
            other => panic!("{other:?}"),
        }
        // skrip yang gagal melaporkan galat, bukan crash
        let bad = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(bad.path(), "import sys\nsys.stderr.write('boom\\n')\nsys.exit(3)\n").unwrap();
        let err = run_custom(bad.path(), &input).await.unwrap_err().to_string();
        assert!(err.contains("boom"), "{err}");
    });
}

#[test]
fn commands_init_makes_examples_discoverable() {
    let env = env_with_provider("uji", "openai", "http://127.0.0.1:9/v1", None);
    let out = zvx(&env).args(["commands", "init"]).output().unwrap();
    assert!(out.status.success());
    let list = zvx(&env).args(["commands", "list"]).output().unwrap();
    let t = String::from_utf8_lossy(&list.stdout);
    assert!(t.contains("/ringkas") && t.contains("/waktu") && t.contains("/statistik"), "{t}");
}


// ---------- tool calling lewat jaringan (streaming) ----------

fn run_stream(kind_id: &str, base: &str, with_results: bool) -> (Vec<zvx::chat::ToolCall>, String) {
    use zvx::chat::{ChatMessage, ToolCall, ToolSpec};
    let mut def = zvx::presets::find_preset(kind_id).unwrap();
    def.base_url = base.to_string();
    let call = ToolCall { id: "c1".into(), name: "make_dir".into(), arguments: serde_json::json!({"path": "lama"}), signature: None };
    let mut messages = vec![ChatMessage::user("buat folder proyek")];
    if with_results {
        messages.push(ChatMessage::assistant_with_calls("", vec![call.clone()]));
        messages.push(ChatMessage::tool_result(&call, "Folder lama dibuat.", false));
    }
    let req = zvx::provider::Request {
        def,
        key: Some("k-uji-123456".into()),
        model: "m1".into(),
        system: Some("Kamu agen.".into()),
        messages,
        max_tokens: 256,
        tools: vec![ToolSpec { name: "make_dir".into(), description: "Buat folder".into(), parameters: serde_json::json!({"type": "object", "properties": {"path": {"type": "string"}}, "required": ["path"]}) }],
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut text = String::new();
    let calls = rt.block_on(zvx::provider::stream_chat(&zvx::provider::http_client(), &req, |t| text.push_str(&t))).expect("stream gagal");
    (calls, text)
}

#[test]
fn openai_tool_call_streams_over_http_and_request_carries_tools() {
    let m = mock(Box::new(|_| {
        (
            200,
            "text/event-stream",
            sse(&[
                "data: {\"choices\":[{\"delta\":{\"content\":\"Baik. \"}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_9\",\"function\":{\"name\":\"make_dir\",\"arguments\":\"{\\\"pa\"}}]}}]}\n\n",
                "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"th\\\":\\\"baru\\\"}\"}}]}}]}\n\n",
                "data: [DONE]\n\n",
            ]),
        )
    }));
    let (calls, text) = run_stream("openai", &format!("{}/v1", m.base), true);
    assert_eq!(text, "Baik. ");
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].id.as_str(), calls[0].name.as_str()), ("call_9", "make_dir"));
    assert_eq!(calls[0].arguments, serde_json::json!({"path": "baru"}));
    let seen = m.seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["tools"][0]["function"]["name"], "make_dir");
    assert_eq!(body["messages"][3]["role"], "tool", "hasil tool dikirim balik: {body}");
    assert_eq!(body["messages"][2]["tool_calls"][0]["function"]["arguments"], "{\"path\":\"lama\"}");
}

#[test]
fn anthropic_tool_use_streams_over_http() {
    let m = mock(Box::new(|_| {
        (
            200,
            "text/event-stream",
            sse(&[
                "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_7\",\"name\":\"make_dir\",\"input\":{}}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"path\\\": \\\"\"}}\n\n",
                "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"proyek\\\"}\"}}\n\n",
                "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
            ]),
        )
    }));
    let (calls, _) = run_stream("anthropic", &format!("{}/v1", m.base), true);
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].id.as_str(), &calls[0].arguments), ("toolu_7", &serde_json::json!({"path": "proyek"})));
    let seen = m.seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["tools"][0]["name"], "make_dir");
    assert_eq!(body["messages"][2]["content"][0]["type"], "tool_result");
    assert_eq!(body["messages"][2]["content"][0]["tool_use_id"], "c1");
}

#[test]
fn gemini_function_call_streams_over_http() {
    let m = mock(Box::new(|_| {
        (200, "text/event-stream", sse(&["data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"make_dir\",\"args\":{\"path\":\"gem\"}},\"thoughtSignature\":\"TTD\"}]}}]}\n\n"]))
    }));
    let (calls, _) = run_stream("gemini", &format!("{}/v1beta", m.base), false);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].arguments, serde_json::json!({"path": "gem"}));
    assert_eq!(calls[0].signature.as_deref(), Some("TTD"));
    let seen = m.seen.lock().unwrap();
    let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
    assert_eq!(body["tools"][0]["functionDeclarations"][0]["name"], "make_dir");
}

#[test]
fn plain_answers_return_no_tool_calls() {
    let m = mock(Box::new(|_| (200, "text/event-stream", sse(&["data: {\"choices\":[{\"delta\":{\"content\":\"hai\"}}]}\n\ndata: [DONE]\n\n"]))));
    let (calls, text) = run_stream("openai", &format!("{}/v1", m.base), false);
    assert!(calls.is_empty());
    assert_eq!(text, "hai");
}
