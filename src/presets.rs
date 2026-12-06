//! Preset provider. Semua URL dapat diubah/ditimpa lewat config.toml; model TIDAK ditulis tetap
//! di sini — daftar model selalu diambil dari provider.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Format OpenAI Chat Completions (dipakai sebagian besar provider).
    Openai,
    Anthropic,
    Gemini,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProviderDef {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub base_url: String,
    /// Nama variabel lingkungan yang dicek untuk kunci API (urutan prioritas).
    #[serde(default)]
    pub env: Vec<String>,
    /// False untuk server lokal tanpa kunci (Ollama, LM Studio).
    #[serde(default = "yes")]
    pub needs_key: bool,
}

fn yes() -> bool {
    true
}

fn p(id: &str, name: &str, kind: Kind, base: &str, env: &[&str], needs_key: bool) -> ProviderDef {
    ProviderDef {
        id: id.into(),
        name: name.into(),
        kind,
        base_url: base.into(),
        env: env.iter().map(|s| s.to_string()).collect(),
        needs_key,
    }
}

pub fn presets() -> Vec<ProviderDef> {
    use Kind::*;
    vec![
        p("openai", "OpenAI", Openai, "https://api.openai.com/v1", &["OPENAI_API_KEY"], true),
        p("anthropic", "Anthropic", Anthropic, "https://api.anthropic.com/v1", &["ANTHROPIC_API_KEY"], true),
        p("gemini", "Google Gemini", Gemini, "https://generativelanguage.googleapis.com/v1beta", &["GEMINI_API_KEY", "GOOGLE_API_KEY"], true),
        p("openrouter", "OpenRouter", Openai, "https://openrouter.ai/api/v1", &["OPENROUTER_API_KEY"], true),
        p("groq", "Groq", Openai, "https://api.groq.com/openai/v1", &["GROQ_API_KEY"], true),
        p("together", "Together AI", Openai, "https://api.together.xyz/v1", &["TOGETHER_API_KEY"], true),
        p("mistral", "Mistral", Openai, "https://api.mistral.ai/v1", &["MISTRAL_API_KEY"], true),
        p("deepseek", "DeepSeek", Openai, "https://api.deepseek.com/v1", &["DEEPSEEK_API_KEY"], true),
        p("xai", "xAI", Openai, "https://api.x.ai/v1", &["XAI_API_KEY"], true),
        p("ollama", "Ollama (lokal)", Openai, "http://localhost:11434/v1", &[], false),
        p("lmstudio", "LM Studio (lokal)", Openai, "http://localhost:1234/v1", &[], false),
    ]
}

pub fn find_preset(id: &str) -> Option<ProviderDef> {
    presets().into_iter().find(|p| p.id == id)
}
