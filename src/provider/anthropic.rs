use super::sse::SseEvent;
use super::{Flow, Request, ToolDelta};
use crate::chat::Role;
use serde_json::{json, Value};

pub const VERSION: &str = "2023-06-01";

pub fn body(req: &Request) -> Value {
    let mut msgs: Vec<Value> = Vec::new();
    // semua hasil tool berurutan harus digabung dalam SATU pesan user (aturan API Anthropic)
    let mut results: Vec<Value> = Vec::new();
    let flush = |results: &mut Vec<Value>, msgs: &mut Vec<Value>| {
        if !results.is_empty() {
            msgs.push(json!({"role": "user", "content": std::mem::take(results)}));
        }
    };
    for m in &req.messages {
        match m.role {
            Role::Tool => {
                let mut block = json!({"type": "tool_result", "tool_use_id": m.tool_call_id, "content": m.content});
                if m.is_error {
                    block["is_error"] = json!(true);
                }
                results.push(block);
            }
            Role::User => {
                flush(&mut results, &mut msgs);
                msgs.push(json!({"role": "user", "content": m.content}));
            }
            Role::Assistant => {
                flush(&mut results, &mut msgs);
                if m.tool_calls.is_empty() {
                    msgs.push(json!({"role": "assistant", "content": m.content}));
                } else {
                    let mut blocks: Vec<Value> = Vec::new();
                    if !m.content.trim().is_empty() {
                        blocks.push(json!({"type": "text", "text": m.content}));
                    }
                    for c in &m.tool_calls {
                        blocks.push(json!({"type": "tool_use", "id": c.id, "name": c.name, "input": c.arguments}));
                    }
                    msgs.push(json!({"role": "assistant", "content": blocks}));
                }
            }
        }
    }
    flush(&mut results, &mut msgs);
    let mut b = json!({ "model": req.model, "max_tokens": req.max_tokens, "stream": true, "messages": msgs });
    if let Some(s) = req.system.as_deref().filter(|s| !s.trim().is_empty()) {
        b["system"] = json!(s);
    }
    if !req.tools.is_empty() {
        b["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.parameters}))
            .collect::<Vec<_>>()
            .into();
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
    let ty = v.get("type").and_then(|t| t.as_str()).or(ev.event.as_deref()).unwrap_or("");
    let index = v.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
    match ty {
        "content_block_start" => {
            if v.pointer("/content_block/type").and_then(|t| t.as_str()) == Some("tool_use") {
                return Ok(Flow::Tools(vec![ToolDelta {
                    index,
                    id: v.pointer("/content_block/id").and_then(|x| x.as_str()).map(String::from),
                    name: v.pointer("/content_block/name").and_then(|x| x.as_str()).map(String::from),
                    args: String::new(),
                    whole: false,
                    signature: None,
                }]));
            }
            Ok(Flow::Skip)
        }
        "content_block_delta" => match v.pointer("/delta/type").and_then(|t| t.as_str()) {
            Some("input_json_delta") => Ok(Flow::Tools(vec![ToolDelta {
                index,
                id: None,
                name: None,
                args: v.pointer("/delta/partial_json").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                whole: false,
                signature: None,
            }])),
            _ => match v.pointer("/delta/text").and_then(|t| t.as_str()) {
                Some(t) if !t.is_empty() => Ok(Flow::Delta(t.to_string())),
                _ => Ok(Flow::Skip),
            },
        },
        "message_stop" => Ok(Flow::Done),
        "error" => Err(v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("galat tak dikenal").to_string()),
        _ => Ok(Flow::Skip),
    }
}
