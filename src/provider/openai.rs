use super::sse::SseEvent;
use super::{Flow, Request, ToolDelta};
use crate::chat::Role;
use serde_json::{json, Value};

pub fn body(req: &Request) -> Value {
    let mut msgs: Vec<Value> = Vec::new();
    if let Some(s) = req.system.as_deref().filter(|s| !s.trim().is_empty()) {
        msgs.push(json!({"role": "system", "content": s}));
    }
    for m in &req.messages {
        match m.role {
            Role::User => msgs.push(json!({"role": "user", "content": m.content})),
            Role::Assistant if m.tool_calls.is_empty() => msgs.push(json!({"role": "assistant", "content": m.content})),
            Role::Assistant => {
                let calls: Vec<Value> = m
                    .tool_calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments.to_string()}}))
                    .collect();
                let content = if m.content.is_empty() { Value::Null } else { json!(m.content) };
                msgs.push(json!({"role": "assistant", "content": content, "tool_calls": calls}));
            }
            Role::Tool => msgs.push(json!({"role": "tool", "tool_call_id": m.tool_call_id, "content": m.content})),
        }
    }
    let mut b = json!({ "model": req.model, "messages": msgs, "stream": true });
    if !req.tools.is_empty() {
        b["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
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
    if data == "[DONE]" {
        return Ok(Flow::Done);
    }
    let v: Value = match serde_json::from_str(data) {
        Ok(v) => v,
        Err(_) => return Ok(Flow::Skip),
    };
    if let Some(err) = v.get("error") {
        let msg = err.get("message").and_then(|m| m.as_str()).or_else(|| err.as_str()).unwrap_or("galat tak dikenal");
        return Err(msg.to_string());
    }
    if let Some(calls) = v.pointer("/choices/0/delta/tool_calls").and_then(|c| c.as_array()) {
        let deltas: Vec<ToolDelta> = calls
            .iter()
            .enumerate()
            .map(|(pos, c)| {
                let args = match c.pointer("/function/arguments") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(other) => other.to_string(),
                };
                ToolDelta {
                    index: c.get("index").and_then(|i| i.as_u64()).map(|i| i as usize).unwrap_or(pos),
                    id: c.get("id").and_then(|i| i.as_str()).map(String::from),
                    name: c.pointer("/function/name").and_then(|n| n.as_str()).map(String::from),
                    args,
                    whole: false,
                    signature: None,
                }
            })
            .collect();
        if !deltas.is_empty() {
            return Ok(Flow::Tools(deltas));
        }
    }
    match v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()) {
        Some(t) if !t.is_empty() => Ok(Flow::Delta(t.to_string())),
        _ => Ok(Flow::Skip),
    }
}
