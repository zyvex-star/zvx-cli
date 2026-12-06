//! Lapisan provider: satu antarmuka untuk OpenAI-compatible, Anthropic, dan Gemini.

pub mod anthropic;
pub mod gemini;
pub mod openai;
pub mod sse;

use crate::chat::{ChatMessage, ToolCall, ToolSpec};
use crate::presets::{Kind, ProviderDef};
use crate::util::{now_secs, redact, truncate_chars};
use futures_util::StreamExt;
use serde_json::Value;
use sse::{SseEvent, SseParser};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Request {
    pub def: ProviderDef,
    pub key: Option<String>,
    pub model: String,
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    pub max_tokens: u32,
    pub tools: Vec<ToolSpec>,
}

/// Potongan permintaan tool dari aliran respons (bisa datang bertahap).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDelta {
    pub index: usize,
    pub id: Option<String>,
    pub name: Option<String>,
    pub args: String,
    /// True bila `args` sudah lengkap dalam satu potongan (Gemini).
    pub whole: bool,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Flow {
    Delta(String),
    Tools(Vec<ToolDelta>),
    Done,
    Skip,
}

#[derive(Default)]
struct Partial {
    id: String,
    name: String,
    args: String,
    signature: Option<String>,
}

#[derive(Default)]
pub struct ToolAcc {
    parts: std::collections::BTreeMap<usize, Partial>,
    whole_next: usize,
}

impl ToolAcc {
    pub fn add(&mut self, d: ToolDelta) {
        let idx = if d.whole {
            self.whole_next += 1;
            10_000 + self.whole_next
        } else {
            d.index
        };
        let p = self.parts.entry(idx).or_default();
        if let Some(id) = d.id.filter(|i| !i.is_empty()) {
            p.id = id;
        }
        if let Some(n) = d.name.filter(|n| !n.is_empty()) {
            p.name = n;
        }
        p.args.push_str(&d.args);
        if d.signature.is_some() {
            p.signature = d.signature;
        }
    }

    pub fn finish(self) -> Vec<ToolCall> {
        let stamp = now_secs();
        let mut out = Vec::new();
        for (n, (_, p)) in self.parts.into_iter().enumerate() {
            if p.name.is_empty() {
                continue;
            }
            let arguments = if p.args.trim().is_empty() {
                serde_json::json!({})
            } else {
                match serde_json::from_str::<Value>(&p.args) {
                    Ok(v) if v.is_object() => v,
                    _ => serde_json::json!({"_invalid_arguments": p.args}),
                }
            };
            let id = if p.id.is_empty() { format!("call_{stamp}_{n}") } else { p.id };
            out.push(ToolCall { id, name: p.name, arguments, signature: p.signature });
        }
        out
    }
}

/// Galat yang sudah ramah pengguna (Bahasa Indonesia) dan sudah disensor dari kunci API.
#[derive(Debug, Clone)]
pub struct ProviderError(pub String);

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProviderError {}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("zvx/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .build()
        .expect("klien HTTP gagal dibuat")
}

fn error_message_from_body(body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(m) = v.pointer("/error/message").and_then(|x| x.as_str()) {
            return m.to_string();
        }
        if let Some(m) = v.get("error").and_then(|x| x.as_str()) {
            return m.to_string();
        }
        if let Some(m) = v.get("message").and_then(|x| x.as_str()) {
            return m.to_string();
        }
    }
    body.trim().to_string()
}

/// Terjemahkan status HTTP menjadi pesan yang memberi tahu apa yang bisa dilakukan.
pub fn friendly_status(provider: &str, status: u16, body: &str, key: Option<&str>) -> ProviderError {
    let detail = truncate_chars(&redact(&error_message_from_body(body), key), 300);
    let head = match status {
        400 => "Permintaan ditolak (400). Cek nama model dan isi pesan".to_string(),
        401 | 403 => format!("Kunci API ditolak oleh {provider} ({status}). Perbarui lewat /connect (layar interaktif) atau `zvx auth set <provider>`"),
        404 => "Tidak ditemukan (404). Cek URL provider atau nama model (/models)".to_string(),
        408 | 504 => format!("{provider} terlalu lama merespons ({status}). Coba lagi"),
        429 => format!("Batas pemakaian {provider} tercapai (429). Tunggu sebentar atau ganti model/provider"),
        500..=599 => format!("{provider} sedang bermasalah ({status}). Coba lagi nanti"),
        _ => format!("{provider} membalas dengan status {status}"),
    };
    if detail.is_empty() {
        ProviderError(head + ".")
    } else {
        ProviderError(format!("{head}: {detail}"))
    }
}

fn net_error(provider: &str, e: reqwest::Error, key: Option<&str>) -> ProviderError {
    let msg = redact(&e.to_string(), key);
    if e.is_connect() {
        ProviderError(format!("Tidak bisa terhubung ke {provider}. Cek koneksi internet atau URL provider ({msg})"))
    } else if e.is_timeout() {
        ProviderError(format!("Koneksi ke {provider} kehabisan waktu"))
    } else {
        ProviderError(format!("Galat jaringan ke {provider}: {msg}"))
    }
}

fn require_key(req_key: &Option<String>, def: &ProviderDef) -> Result<(), ProviderError> {
    if def.needs_key && req_key.is_none() {
        return Err(ProviderError(format!(
            "Belum ada kunci API untuk {}. Jalankan /connect atau set variabel lingkungan.",
            def.name
        )));
    }
    Ok(())
}

/// Kirim percakapan dan panggil `on_delta` untuk setiap potongan teks yang tiba.
pub async fn stream_chat<F>(client: &reqwest::Client, req: &Request, mut on_delta: F) -> Result<Vec<ToolCall>, ProviderError>
where
    F: FnMut(String),
{
    require_key(&req.key, &req.def)?;
    let key = req.key.as_deref();
    let name = req.def.name.as_str();

    let builder = match req.def.kind {
        Kind::Openai => {
            let mut b = client.post(format!("{}/chat/completions", req.def.base_url)).json(&openai::body(req));
            if let Some(k) = key {
                b = b.bearer_auth(k);
            }
            b
        }
        Kind::Anthropic => client
            .post(format!("{}/messages", req.def.base_url))
            .header("x-api-key", key.unwrap_or_default())
            .header("anthropic-version", anthropic::VERSION)
            .json(&anthropic::body(req)),
        Kind::Gemini => client
            .post(gemini::stream_url(&req.def.base_url, &req.model))
            .header("x-goog-api-key", key.unwrap_or_default())
            .json(&gemini::body(req)),
    };

    let resp = builder.send().await.map_err(|e| net_error(name, e, key))?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        return Err(friendly_status(name, status.as_u16(), &body, key));
    }

    let handler: fn(&SseEvent) -> Result<Flow, String> = match req.def.kind {
        Kind::Openai => openai::handle,
        Kind::Anthropic => anthropic::handle,
        Kind::Gemini => gemini::handle,
    };

    let mut stream = resp.bytes_stream();
    let mut parser = SseParser::default();
    let mut got_any = false;
    let mut acc = ToolAcc::default();

    let mut process = |events: Vec<SseEvent>, on_delta: &mut F| -> Result<bool, ProviderError> {
        for ev in events {
            match handler(&ev).map_err(|m| ProviderError(format!("{name}: {}", redact(&m, key))))? {
                Flow::Delta(t) => {
                    got_any = true;
                    on_delta(t)
                }
                Flow::Tools(ds) => {
                    got_any = true;
                    for d in ds {
                        acc.add(d);
                    }
                }
                Flow::Done => return Ok(true),
                Flow::Skip => {}
            }
        }
        Ok(false)
    };

    let mut finished = false;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| net_error(name, e, key))?;
        if process(parser.push(&chunk), &mut on_delta)? {
            finished = true;
            break;
        }
    }
    if !finished {
        process(parser.finish(), &mut on_delta)?;
    }
    if !got_any {
        return Err(ProviderError(format!("{name} tidak mengirim jawaban apa pun. Cek nama model (/models).")));
    }
    Ok(acc.finish())
}

/// Ambil daftar model langsung dari provider (tidak ditulis tetap di kode).
pub async fn list_models(client: &reqwest::Client, def: &ProviderDef, key: Option<&str>) -> Result<Vec<String>, ProviderError> {
    if def.needs_key && key.is_none() {
        return Err(ProviderError(format!("Belum ada kunci API untuk {}.", def.name)));
    }
    let name = def.name.as_str();
    let builder = match def.kind {
        Kind::Openai => {
            let mut b = client.get(format!("{}/models", def.base_url));
            if let Some(k) = key {
                b = b.bearer_auth(k);
            }
            b
        }
        Kind::Anthropic => client
            .get(format!("{}/models?limit=1000", def.base_url))
            .header("x-api-key", key.unwrap_or_default())
            .header("anthropic-version", anthropic::VERSION),
        Kind::Gemini => client
            .get(format!("{}/models?pageSize=1000", def.base_url))
            .header("x-goog-api-key", key.unwrap_or_default()),
    };
    let resp = builder.timeout(Duration::from_secs(20)).send().await.map_err(|e| net_error(name, e, key))?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| net_error(name, e, key))?;
    if !status.is_success() {
        return Err(friendly_status(name, status.as_u16(), &body, key));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|_| ProviderError(format!("Daftar model dari {name} tidak bisa dibaca.")))?;
    let mut ids = parse_models(def.kind, &v);
    ids.sort();
    ids.dedup();
    Ok(ids)
}

pub fn parse_models(kind: Kind, v: &Value) -> Vec<String> {
    match kind {
        Kind::Openai | Kind::Anthropic => v
            .get("data")
            .and_then(|d| d.as_array())
            .map(|a| a.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).map(String::from)).collect())
            .unwrap_or_default(),
        Kind::Gemini => v
            .get("models")
            .and_then(|d| d.as_array())
            .map(|a| {
                a.iter()
                    .filter(|m| {
                        m.get("supportedGenerationMethods")
                            .and_then(|s| s.as_array())
                            .map(|s| s.iter().any(|x| x.as_str() == Some("generateContent")))
                            .unwrap_or(true)
                    })
                    .filter_map(|m| m.get("name").and_then(|n| n.as_str()))
                    .map(|n| n.strip_prefix("models/").unwrap_or(n).to_string())
                    .collect()
            })
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::ChatMessage;
    use crate::presets::find_preset;

    fn req(kind_id: &str) -> Request {
        Request {
            def: find_preset(kind_id).unwrap(),
            key: Some("sk-rahasia-123456".into()),
            model: "m1".into(),
            system: Some("Kamu ramah.".into()),
            messages: vec![ChatMessage::user("halo"), ChatMessage::assistant("hai"), ChatMessage::user("apa kabar")],
            max_tokens: 1024,
            tools: vec![],
        }
    }

    #[test]
    fn status_messages_are_actionable_and_redacted() {
        let e = friendly_status("OpenAI", 401, r#"{"error":{"message":"bad key sk-rahasia-123456"}}"#, Some("sk-rahasia-123456"));
        assert!(e.0.contains("/connect") && e.0.contains("zvx auth set"));
        assert!(!e.0.contains("sk-rahasia-123456"));
        assert!(friendly_status("X", 429, "", None).0.contains("429"));
        assert!(friendly_status("X", 503, "down", None).0.contains("bermasalah"));
    }

    #[test]
    fn openai_body_has_system_first_and_stream() {
        let b = openai::body(&req("openai"));
        assert_eq!(b["stream"], true);
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][3]["content"], "apa kabar");
    }

    #[test]
    fn anthropic_body_separates_system() {
        let b = anthropic::body(&req("anthropic"));
        assert_eq!(b["system"], "Kamu ramah.");
        assert_eq!(b["max_tokens"], 1024);
        assert_eq!(b["messages"][0]["role"], "user");
        assert_eq!(b["messages"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn gemini_body_uses_model_role_and_system_instruction() {
        let b = gemini::body(&req("gemini"));
        assert_eq!(b["contents"][1]["role"], "model");
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "Kamu ramah.");
        assert_eq!(gemini::stream_url("https://x/v1beta", "gemini-x"), "https://x/v1beta/models/gemini-x:streamGenerateContent?alt=sse");
        assert_eq!(gemini::stream_url("https://x/v1beta", "models/gemini-x"), "https://x/v1beta/models/gemini-x:streamGenerateContent?alt=sse");
    }

    #[test]
    fn openai_handler_reads_deltas_and_done() {
        let ev = |d: &str| SseEvent { event: None, data: d.into() };
        assert_eq!(openai::handle(&ev(r#"{"choices":[{"delta":{"content":"Ha"}}]}"#)), Ok(Flow::Delta("Ha".into())));
        assert_eq!(openai::handle(&ev(r#"{"choices":[{"delta":{"role":"assistant"}}]}"#)), Ok(Flow::Skip));
        assert_eq!(openai::handle(&ev("[DONE]")), Ok(Flow::Done));
        assert!(openai::handle(&ev(r#"{"error":{"message":"kuota habis"}}"#)).unwrap_err().contains("kuota habis"));
    }

    #[test]
    fn anthropic_handler_reads_text_delta() {
        let ev = |d: &str| SseEvent { event: None, data: d.into() };
        assert_eq!(
            anthropic::handle(&ev(r#"{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hai"}}"#)),
            Ok(Flow::Delta("Hai".into()))
        );
        assert_eq!(anthropic::handle(&ev(r#"{"type":"message_stop"}"#)), Ok(Flow::Done));
        assert_eq!(anthropic::handle(&ev(r#"{"type":"ping"}"#)), Ok(Flow::Skip));
        assert!(anthropic::handle(&ev(r#"{"type":"error","error":{"message":"overloaded"}}"#)).is_err());
    }

    #[test]
    fn gemini_handler_joins_parts() {
        let ev = SseEvent { event: None, data: r#"{"candidates":[{"content":{"parts":[{"text":"a"},{"text":"b"}]}}]}"#.into() };
        assert_eq!(gemini::handle(&ev), Ok(Flow::Delta("ab".into())));
    }

    #[test]
    fn parse_model_lists() {
        let o: Value = serde_json::from_str(r#"{"data":[{"id":"b"},{"id":"a"}]}"#).unwrap();
        assert_eq!(parse_models(Kind::Openai, &o), vec!["b", "a"]);
        let g: Value = serde_json::from_str(
            r#"{"models":[{"name":"models/g1","supportedGenerationMethods":["generateContent"]},{"name":"models/emb","supportedGenerationMethods":["embedContent"]}]}"#,
        )
        .unwrap();
        assert_eq!(parse_models(Kind::Gemini, &g), vec!["g1"]);
    }

    // ---------- tool calling ----------

    use crate::chat::{ToolCall as TC, ToolSpec as TS};
    use serde_json::json;

    fn tc(id: &str, name: &str, args: Value) -> TC {
        TC { id: id.into(), name: name.into(), arguments: args, signature: None }
    }

    fn tool_req(kind_id: &str) -> Request {
        let (c1, c2) = (tc("c1", "make_dir", json!({"path": "a"})), tc("c2", "make_dir", json!({"path": "b"})));
        let mut sig_call = c1.clone();
        sig_call.signature = Some("SIG123".into());
        Request {
            def: find_preset(kind_id).unwrap(),
            key: Some("k-123456".into()),
            model: "m1".into(),
            system: None,
            messages: vec![
                ChatMessage::user("buat dua folder"),
                ChatMessage::assistant_with_calls("", vec![if kind_id == "gemini" { sig_call } else { c1.clone() }, c2.clone()]),
                ChatMessage::tool_result(&c1, "Folder a dibuat.", false),
                ChatMessage::tool_result(&c2, "Ditolak oleh pengguna.", true),
            ],
            max_tokens: 100,
            tools: vec![TS { name: "make_dir".into(), description: "Buat folder".into(), parameters: json!({"type": "object", "properties": {"path": {"type": "string"}}}) }],
        }
    }

    #[test]
    fn openai_body_carries_tools_calls_and_results() {
        let b = openai::body(&tool_req("openai"));
        assert_eq!(b["tools"][0]["type"], "function");
        assert_eq!(b["tools"][0]["function"]["name"], "make_dir");
        let a = &b["messages"][1];
        assert_eq!(a["role"], "assistant");
        assert!(a["content"].is_null(), "assistant tanpa teks → content null");
        assert_eq!(a["tool_calls"][0]["id"], "c1");
        assert_eq!(a["tool_calls"][0]["function"]["arguments"], "{\"path\":\"a\"}", "argumen berupa string JSON");
        assert_eq!(b["messages"][2], json!({"role": "tool", "tool_call_id": "c1", "content": "Folder a dibuat."}));
        assert_eq!(b["messages"][3]["tool_call_id"], "c2");
    }

    #[test]
    fn anthropic_body_merges_results_into_one_user_message() {
        let b = anthropic::body(&tool_req("anthropic"));
        let m = b["messages"].as_array().unwrap();
        assert_eq!(m.len(), 3, "user, assistant, SATU user berisi semua hasil: {m:?}");
        let blocks = m[1]["content"].as_array().unwrap();
        assert_eq!(blocks.len(), 2, "tanpa blok teks kosong");
        assert_eq!(blocks[0], json!({"type": "tool_use", "id": "c1", "name": "make_dir", "input": {"path": "a"}}));
        let results = m[2]["content"].as_array().unwrap();
        assert_eq!(m[2]["role"], "user");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "c1");
        assert!(results[0].get("is_error").is_none());
        assert_eq!(results[1]["is_error"], true);
        assert_eq!(b["tools"][0]["input_schema"]["type"], "object");
    }

    #[test]
    fn gemini_body_uses_function_parts_and_echoes_signature() {
        let b = gemini::body(&tool_req("gemini"));
        let c = b["contents"].as_array().unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!(c[1]["role"], "model");
        assert_eq!(c[1]["parts"][0]["functionCall"]["name"], "make_dir");
        assert_eq!(c[1]["parts"][0]["thoughtSignature"], "SIG123");
        assert!(c[1]["parts"][1].get("thoughtSignature").is_none());
        assert_eq!(c[2]["role"], "user");
        assert_eq!(c[2]["parts"].as_array().unwrap().len(), 2, "hasil digabung dalam satu giliran");
        assert_eq!(c[2]["parts"][0]["functionResponse"]["response"]["result"], "Folder a dibuat.");
        assert_eq!(c[2]["parts"][1]["functionResponse"]["response"]["error"], "Ditolak oleh pengguna.");
        assert_eq!(b["tools"][0]["functionDeclarations"][0]["name"], "make_dir");
    }

    fn feed(kind: Kind, events: &[&str]) -> (String, Vec<TC>) {
        let handler: fn(&SseEvent) -> Result<Flow, String> = match kind {
            Kind::Openai => openai::handle,
            Kind::Anthropic => anthropic::handle,
            Kind::Gemini => gemini::handle,
        };
        let (mut text, mut acc) = (String::new(), ToolAcc::default());
        for e in events {
            match handler(&SseEvent { event: None, data: (*e).into() }).unwrap() {
                Flow::Delta(t) => text.push_str(&t),
                Flow::Tools(ds) => ds.into_iter().for_each(|d| acc.add(d)),
                _ => {}
            }
        }
        (text, acc.finish())
    }

    #[test]
    fn openai_tool_call_arguments_are_assembled_from_fragments() {
        let (text, calls) = feed(
            Kind::Openai,
            &[
                r#"{"choices":[{"delta":{"content":"Siap. "}}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"make_dir","arguments":""}}]}}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"pa"}}]}}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"x\"}"}},{"index":1,"id":"call_b","function":{"name":"list_dir","arguments":"{}"}}]}}]}"#,
                r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            ],
        );
        assert_eq!(text, "Siap. ");
        assert_eq!(calls.len(), 2);
        assert_eq!((calls[0].id.as_str(), calls[0].name.as_str(), &calls[0].arguments), ("call_a", "make_dir", &json!({"path": "x"})));
        assert_eq!(calls[1].name, "list_dir");
    }

    #[test]
    fn anthropic_tool_use_blocks_accumulate_by_block_index() {
        let (text, calls) = feed(
            Kind::Anthropic,
            &[
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Oke"}}"#,
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"write_file","input":{}}}"#,
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"path\":\"a.txt\","}}"#,
                r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\"content\":\"hai\"}"}}"#,
                r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            ],
        );
        assert_eq!(text, "Oke");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].id, "toolu_1");
        assert_eq!(calls[0].arguments, json!({"path": "a.txt", "content": "hai"}));
    }

    #[test]
    fn gemini_function_calls_arrive_whole_with_signature() {
        let (_, calls) = feed(
            Kind::Gemini,
            &[
                r#"{"candidates":[{"content":{"parts":[{"functionCall":{"name":"make_dir","args":{"path":"x"}},"thoughtSignature":"S1"},{"functionCall":{"name":"make_dir","args":{"path":"y"}}}]}}]}"#,
            ],
        );
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].signature.as_deref(), Some("S1"));
        assert_eq!(calls[1].arguments, json!({"path": "y"}));
        assert!(calls[0].id.starts_with("call_") && calls[0].id != calls[1].id, "id dibuat unik karena Gemini tidak memberi id");
    }

    #[test]
    fn tool_accumulator_survives_garbage() {
        let mut acc = ToolAcc::default();
        acc.add(ToolDelta { index: 0, id: Some("x".into()), name: Some("make_dir".into()), args: "{rusak".into(), whole: false, signature: None });
        acc.add(ToolDelta { index: 1, id: None, name: None, args: "{}".into(), whole: false, signature: None }); // tanpa nama → dibuang
        acc.add(ToolDelta { index: 2, id: None, name: Some("list_dir".into()), args: "".into(), whole: false, signature: None });
        let calls = acc.finish();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].arguments["_invalid_arguments"], "{rusak");
        assert_eq!(calls[1].arguments, json!({}));
    }
}
