use super::sse::SseEvent;
use super::{Flow, Request, ToolDelta};
use crate::chat::Role;
use serde_json::{json, Value};

pub fn stream_url(base: &str, model: &str) -> String {
    let m = model.strip_prefix("models/").unwrap_or(model);
    format!("{base}/models/{m}:streamGenerateContent?alt=sse")
}

pub fn body(req: &Request) -> Value {
    let mut contents: Vec<Value> = Vec::new();
    let mut responses: Vec<Value> = Vec::new();
    let flush = |responses: &mut Vec<Value>, contents: &mut Vec<Value>| {
        if !responses.is_empty() {
            contents.push(json!({"role": "user", "parts": std::mem::take(responses)}));
        }
    };
    for m in &req.messages {
        match m.role {
            Role::Tool => {
                let payload = if m.is_error { json!({"error": m.content}) } else { json!({"result": m.content}) };
                responses.push(json!({"functionResponse": {"name": m.tool_name, "response": payload}}));
            }
            Role::User => {
                flush(&mut responses, &mut contents);
                contents.push(json!({"role": "user", "parts": [{"text": m.content}]}));
            }
            Role::Assistant => {
                flush(&mut responses, &mut contents);
                let mut parts: Vec<Value> = Vec::new();
                if !m.content.is_empty() {
                    parts.push(json!({"text": m.content}));
                }
                for c in &m.tool_calls {
                    let mut p = json!({"functionCall": {"name": c.name, "args": c.arguments}});
                    if let Some(sig) = &c.signature {
                        p["thoughtSignature"] = json!(sig);
                    }
                    parts.push(p);
                }
                if parts.is_empty() {
                    parts.push(json!({"text": ""}));
                }
                contents.push(json!({"role": "model", "parts": parts}));
            }
        }
    }
    flush(&mut responses, &mut contents);
    let mut b = json!({ "contents": contents });
    if let Some(s) = req.system.as_deref().filter(|s| !s.trim().is_empty()) {
        b["systemInstruction"] = json!({"parts": [{"text": s}]});
    }
    if !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "parameters": t.parameters}))
            .collect();
        b["tools"] = json!([{ "functionDeclarations": decls }]);
    }
    b
}

pub fn handle(ev: &SseEvent) -> Result<Flow, String> {
    let data = ev.data.trim();
    if data.is_empty() {
        return Ok(Flow::Skip);
    }
    let v: Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(Flow::Skip),
    };
    if let Some(err) = v.get("error") {
        return Err(err.get("message").and_then(|m| m.as_str()).unwrap_or("galat tak dikenal").to_string());
    }
    let Some(parts) = v.pointer("/candidates/0/content/parts").and_then(|p| p.as_array()) else {
        return Ok(Flow::Skip);
    };
    let mut text = String::new();
    let mut calls: Vec<ToolDelta> = Vec::new();
    for p in parts {
        if let Some(fc) = p.get("functionCall") {
            calls.push(ToolDelta {
                index: 0,
                id: None,
                name: fc.get("name").and_then(|n| n.as_str()).map(String::from),
                args: fc.get("args").map(|a| a.to_string()).unwrap_or_default(),
                whole: true,
                signature: p.get("thoughtSignature").and_then(|s| s.as_str()).map(String::from),
            });
        } else if p.get("thought").and_then(|t| t.as_bool()) != Some(true) {
            if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                text.push_str(t);
            }
        }
    }
    if !calls.is_empty() {
        return Ok(Flow::Tools(calls));
    }
    if text.is_empty() {
        Ok(Flow::Skip)
    } else {
        Ok(Flow::Delta(text))
    }
}
