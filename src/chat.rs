use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
    Tool,
}

/// Permintaan model untuk memakai sebuah tool (mis. membuat folder).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    /// Tanda tangan "thought" Gemini; harus dikirim balik apa adanya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

/// Deskripsi tool yang dikirim ke provider (JSON Schema untuk parameter).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

pub const DENIED_TEXT: &str = "Ditolak oleh pengguna.";
pub const CANCELLED_TEXT: &str = "Dibatalkan oleh pengguna.";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: Role,
    pub content: String,
    #[serde(default)]
    pub ts: u64,
    /// Hanya untuk pesan assistant yang meminta tool.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// Hanya untuk pesan hasil tool (role = tool).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_error: bool,
}

impl ChatMessage {
    fn base(role: Role, content: String) -> Self {
        Self { role, content, ts: crate::util::now_secs(), tool_calls: Vec::new(), tool_call_id: None, tool_name: None, is_error: false }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self::base(Role::User, content.into())
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self::base(Role::Assistant, content.into())
    }
    pub fn assistant_with_calls(content: impl Into<String>, calls: Vec<ToolCall>) -> Self {
        let mut m = Self::base(Role::Assistant, content.into());
        m.tool_calls = calls;
        m
    }
    pub fn tool_result(call: &ToolCall, content: impl Into<String>, is_error: bool) -> Self {
        let mut m = Self::base(Role::Tool, content.into());
        m.tool_call_id = Some(call.id.clone());
        m.tool_name = Some(call.name.clone());
        m.is_error = is_error;
        m
    }
}
