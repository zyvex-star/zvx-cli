//! Keadaan aplikasi TUI dan semua logikanya (tanpa menggambar — mudah diuji).

use super::input::TextBuf;
use super::markdown;
use super::theme::Theme;
use crate::chat::{ChatMessage, Role, ToolCall, CANCELLED_TEXT, DENIED_TEXT};
use crate::clipboard;
use crate::commands::{self, CmdKind, CommandInfo, CustomInput, CustomOutput};
use crate::config::{self, Auth, Config};
use crate::presets::{Kind, ProviderDef};
use crate::provider::{self, Request};
use crate::session::{self, Session};
use crate::tools::{self, Described, Mode, Outcome};
use crate::util::{now_secs, rel_time, truncate_chars};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::text::Line;
use tokio::sync::mpsc::UnboundedSender;
use std::collections::HashSet;
use std::path::PathBuf;
use tokio::task::JoinHandle;

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    User(String),
    Assistant(String),
    Notice(String),
    Error(String),
    Tool { id: String, title: String, status: ToolStatus, output: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolStatus {
    Pending,
    Running,
    Ok,
    Error,
    Denied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenKind {
    Normal,
    Compact,
}

#[derive(Debug, Clone)]
struct ToolTurn {
    calls: Vec<ToolCall>,
    idx: usize,
}

#[derive(Debug, Clone)]
pub struct PermState {
    pub call: ToolCall,
    pub desc: Described,
    pub can_always: bool,
    pub danger: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Once,
    Always,
    Deny,
}

pub enum AppEvent {
    Delta { gen: u64, text: String },
    GenDone { gen: u64, result: Result<Vec<ToolCall>, String> },
    ToolResult { turn: u64, outcome: Outcome },
    Models { provider_id: String, result: Result<Vec<String>, String> },
    Custom { name: String, result: Result<CustomOutput, String> },
}

#[derive(Debug, Clone)]
pub struct PickItem {
    pub label: String,
    pub detail: String,
    pub value: String,
    pub manual: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PickerKind {
    Sessions,
    Models(String),
    Providers,
    Connect,
    Theme,
    Permissions,
    Disconnect,
}

#[derive(Debug, Clone)]
pub struct Picker {
    pub title: String,
    pub kind: PickerKind,
    pub items: Vec<PickItem>,
    pub filter: TextBuf,
    pub sel: usize,
    pub loading: bool,
    pub error: Option<String>,
    pub allow_manual: bool,
    pub empty_text: String,
}

impl Picker {
    pub fn visible(&self) -> Vec<PickItem> {
        let f = self.filter.text().trim().to_lowercase();
        let mut v: Vec<PickItem> = self
            .items
            .iter()
            .filter(|i| f.is_empty() || i.label.to_lowercase().contains(&f) || i.detail.to_lowercase().contains(&f))
            .cloned()
            .collect();
        let typed = self.filter.text().trim().to_string();
        if self.allow_manual && !typed.is_empty() && !self.items.iter().any(|i| i.label == typed) {
            v.push(PickItem { label: format!("Pakai ID ini: {typed}"), detail: "manual".into(), value: typed, manual: true });
        }
        v
    }
}

#[derive(Debug, Clone)]
pub enum PromptStep {
    ApiKey(ProviderDef),
    CustomName,
    CustomUrl { name: String },
    CustomKey { name: String, url: String },
}

#[derive(Debug, Clone)]
pub struct PromptState {
    pub title: String,
    pub hint: String,
    pub input: TextBuf,
    pub masked: bool,
    pub step: PromptStep,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfirmAction {
    DeleteSession,
    ClearSession,
}

pub enum Overlay {
    Picker(Picker),
    Prompt(PromptState),
    Confirm { text: String, action: ConfirmAction },
    Permission(PermState),
    Help,
}

pub struct RunOptions {
    pub continue_last: bool,
    pub session: Option<String>,
    pub model: Option<String>,
}

pub struct App {
    pub th: Theme,
    pub cfg: Config,
    pub auth: Auth,
    pub session: Session,
    pub items: Vec<Item>,
    pub cache: Vec<Option<(usize, Vec<Line<'static>>)>>,
    pub provider: Option<ProviderDef>,
    pub model: Option<String>,
    pub input: TextBuf,
    pub commands: Vec<CommandInfo>,
    pub palette_sel: usize,
    pub palette_dismissed: bool,
    pub overlay: Option<Overlay>,
    pub generating: bool,
    pub gen_id: u64,
    pub stream: String,
    handle: Option<JoinHandle<()>>,
    /// Folder kerja untuk tool (sudah canonical).
    pub root: PathBuf,
    tools_turn: Option<ToolTurn>,
    turn_id: u64,
    tool_handle: Option<JoinHandle<()>>,
    grants: HashSet<String>,
    pub show_details: bool,
    redo: Vec<Vec<ChatMessage>>,
    gen_kind: GenKind,
    rounds: usize,
    pub scroll_back: usize,
    pub view_h: usize,
    pub input_w: usize,
    pub toast: Option<(String, u16)>,
    pub tick: usize,
    pub quit: bool,
    tx: UnboundedSender<AppEvent>,
    client: reqwest::Client,
}

fn is_required_arg(hint: &Option<String>) -> bool {
    hint.as_deref().map(|h| h.starts_with('<')).unwrap_or(false)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

impl App {
    pub fn new(opts: RunOptions, tx: UnboundedSender<AppEvent>) -> Self {
        let cfg = config::load_config();
        let auth = config::load_auth();
        let mut notices: Vec<String> = Vec::new();

        let mut session = Session::new();
        if let Some(id) = &opts.session {
            match session::resolve(id).and_then(|full| session::load(&full)) {
                Ok(s) => session = s,
                Err(e) => notices.push(e.to_string()),
            }
        } else if opts.continue_last {
            if let Some(m) = session::list().first() {
                if let Ok(s) = session::load(&m.id) {
                    session = s;
                }
            }
        }

        let th = Theme::named(cfg.theme.as_deref().unwrap_or("teal"));
        let root = std::env::current_dir().ok().and_then(|d| d.canonicalize().ok()).unwrap_or_else(|| PathBuf::from("."));
        let mut app = Self {
            th,
            cfg,
            auth,
            session,
            items: Vec::new(),
            cache: Vec::new(),
            provider: None,
            model: None,
            input: TextBuf::new(),
            commands: commands::all_commands(),
            palette_sel: 0,
            palette_dismissed: false,
            overlay: None,
            generating: false,
            gen_id: 0,
            stream: String::new(),
            handle: None,
            root,
            tools_turn: None,
            turn_id: 0,
            tool_handle: None,
            grants: HashSet::new(),
            show_details: false,
            redo: Vec::new(),
            gen_kind: GenKind::Normal,
            rounds: 0,
            scroll_back: 0,
            view_h: 10,
            input_w: 40,
            toast: None,
            tick: 0,
            quit: false,
            tx,
            client: provider::http_client(),
        };
        app.rebuild_items();
        app.pick_initial_provider(opts.model.as_deref());
        for n in notices {
            app.error(n);
        }
        app
    }

    // ---------- provider aktif ----------

    fn pick_initial_provider(&mut self, flag: Option<&str>) {
        let all = config::all_providers(&self.cfg);
        let from_ref = |r: &str| config::split_model_ref(r).and_then(|(p, m)| all.iter().find(|d| d.id == p).cloned().map(|d| (d, m)));

        if let Some(r) = flag {
            if let Some((d, m)) = from_ref(r) {
                self.provider = Some(d);
                self.model = Some(m);
                return;
            }
            self.error(format!("--model \"{r}\" tidak valid. Format: provider/model"));
        }
        if let (Some(p), Some(m)) = (self.session.provider.clone(), self.session.model.clone()) {
            if let Some(d) = all.iter().find(|d| d.id == p) {
                self.provider = Some(d.clone());
                self.model = Some(m);
                return;
            }
        }
        if let Some(p) = self.cfg.default_provider.clone() {
            if let Some(d) = all.iter().find(|d| d.id == p) {
                self.provider = Some(d.clone());
                self.model = self.cfg.default_model.clone();
                return;
            }
        }
        if let Some(d) = all.iter().find(|d| d.needs_key && config::is_connected(d, &self.auth)) {
            self.provider = Some(d.clone());
        }
    }

    pub fn connected_any(&self) -> bool {
        config::all_providers(&self.cfg).iter().any(|d| d.needs_key && config::is_connected(d, &self.auth))
            || self.provider.is_some()
    }

    pub fn ready(&self) -> bool {
        match (&self.provider, &self.model) {
            (Some(d), Some(_)) => config::is_connected(d, &self.auth),
            _ => false,
        }
    }

    fn set_active(&mut self, def: ProviderDef, model: Option<String>) {
        self.cfg.default_provider = Some(def.id.clone());
        self.cfg.default_model = model.clone();
        if let Err(e) = config::save_config(&self.cfg) {
            self.error(format!("Gagal menyimpan pengaturan: {e}"));
        }
        self.provider = Some(def);
        self.model = model;
    }

    fn reload_config(&mut self) {
        let (dp, dm) = (self.cfg.default_provider.clone(), self.cfg.default_model.clone());
        self.cfg = config::load_config();
        self.cfg.default_provider = dp;
        self.cfg.default_model = dm;
        self.auth = config::load_auth();
    }

    // ---------- item tampilan ----------

    pub fn rebuild_items(&mut self) {
        let msgs = &self.session.messages;
        let mut items: Vec<Item> = Vec::new();
        for (i, m) in msgs.iter().enumerate() {
            match m.role {
                Role::User => items.push(Item::User(m.content.clone())),
                Role::Assistant => {
                    if !m.content.trim().is_empty() {
                        items.push(Item::Assistant(m.content.clone()));
                    }
                    for c in &m.tool_calls {
                        let result = msgs[i + 1..].iter().take_while(|x| x.role == Role::Tool).find(|x| x.tool_call_id.as_deref() == Some(c.id.as_str()));
                        let (status, output) = match result {
                            Some(r) if r.content == DENIED_TEXT || r.content == CANCELLED_TEXT => (ToolStatus::Denied, r.content.clone()),
                            Some(r) if r.is_error => (ToolStatus::Error, r.content.clone()),
                            Some(r) => (ToolStatus::Ok, r.content.clone()),
                            None => (ToolStatus::Error, "(tanpa hasil)".to_string()),
                        };
                        items.push(Item::Tool { id: c.id.clone(), title: tools::describe(c).title, status, output });
                    }
                }
                Role::Tool => {}
            }
        }
        self.cache = vec![None; items.len()];
        self.items = items;
        self.stream.clear();
        self.scroll_back = 0;
    }

    fn push_item(&mut self, it: Item) {
        self.items.push(it);
        self.cache.push(None);
        self.scroll_back = 0;
    }

    pub fn notice(&mut self, s: impl Into<String>) {
        self.push_item(Item::Notice(s.into()));
    }
    pub fn error(&mut self, s: impl Into<String>) {
        self.push_item(Item::Error(s.into()));
    }
    pub fn toast(&mut self, s: impl Into<String>) {
        self.toast = Some((s.into(), 30));
    }

    /// Baris terformat sebuah item (di-cache per lebar).
    pub fn item_lines(&mut self, idx: usize, width: usize) -> Vec<Line<'static>> {
        if let Some(Some((w, lines))) = self.cache.get(idx) {
            if *w == width {
                return lines.clone();
            }
        }
        let th = self.th;
        let lines = match &self.items[idx] {
            Item::Assistant(t) => markdown::render(t, width.saturating_sub(2), &th),
            _ => Vec::new(),
        };
        self.cache[idx] = Some((width, lines.clone()));
        lines
    }

    // ---------- palet "/" ----------

    pub fn palette(&self) -> Option<Vec<CommandInfo>> {
        if self.overlay.is_some() || self.palette_dismissed || self.generating && false {
            return None;
        }
        let t = self.input.text();
        if !t.starts_with('/') || t.chars().any(|c| c.is_whitespace()) {
            return None;
        }
        let v: Vec<CommandInfo> = commands::filter(&self.commands, &t).into_iter().cloned().collect();
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    }

    fn after_input_change(&mut self) {
        self.palette_dismissed = false;
        self.palette_sel = 0;
    }

    // ---------- tick ----------

    pub fn on_tick(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        if let Some((_, n)) = self.toast.as_mut() {
            if *n == 0 {
                self.toast = None;
            } else {
                *n -= 1;
            }
        }
    }

    // ---------- event non-terminal ----------

    pub fn on_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::Delta { gen, text } => {
                if gen == self.gen_id && self.generating {
                    self.stream.push_str(&text);
                }
            }
            AppEvent::GenDone { gen, result } => {
                if gen != self.gen_id || !self.generating {
                    return;
                }
                self.finish_generation(result);
            }
            AppEvent::ToolResult { turn, outcome } => {
                if turn != self.turn_id {
                    return;
                }
                let Some(call) = self.tools_turn.as_ref().and_then(|t| t.calls.get(t.idx)).cloned() else { return };
                self.tool_handle = None;
                let status = if outcome.ok { ToolStatus::Ok } else { ToolStatus::Error };
                self.finish_tool_call(&call, &outcome.text, !outcome.ok, status);
            }
            AppEvent::Models { provider_id, result } => {
                if let Some(Overlay::Picker(p)) = self.overlay.as_mut() {
                    if p.kind == PickerKind::Models(provider_id) {
                        p.loading = false;
                        match result {
                            Ok(ids) => {
                                let current = self.model.clone();
                                p.items = ids
                                    .into_iter()
                                    .map(|id| PickItem {
                                        detail: if current.as_deref() == Some(id.as_str()) { "✓ aktif".into() } else { String::new() },
                                        label: id.clone(),
                                        value: id,
                                        manual: false,
                                    })
                                    .collect();
                                if let Some(cur) = current {
                                    p.sel = p.items.iter().position(|i| i.value == cur).unwrap_or(0);
                                }
                            }
                            Err(e) => p.error = Some(e),
                        }
                    }
                }
            }
            AppEvent::Custom { name, result } => match result {
                Ok(CustomOutput::Message(t)) => {
                    if t.is_empty() {
                        self.notice(format!("/{name} selesai tanpa keluaran."));
                    } else {
                        self.notice(t);
                    }
                }
                Ok(CustomOutput::Prompt(t)) => {
                    if !t.trim().is_empty() {
                        self.send_prompt(t);
                    }
                }
                Ok(CustomOutput::Insert(t)) => {
                    self.input.set(&t);
                    self.after_input_change();
                }
                Err(e) => self.error(format!("/{name}: {e}")),
            },
        }
    }

    fn finish_generation(&mut self, result: Result<Vec<ToolCall>, String>) {
        self.generating = false;
        self.handle = None;
        let text = std::mem::take(&mut self.stream);
        let kind = std::mem::replace(&mut self.gen_kind, GenKind::Normal);

        if kind == GenKind::Compact {
            match result {
                Ok(_) if !text.trim().is_empty() => {
                    self.session.messages = vec![
                        ChatMessage::user("Ringkasan percakapan sebelumnya (hasil /compact):"),
                        ChatMessage::assistant(text),
                    ];
                    self.redo.clear();
                    self.rebuild_items();
                    self.save_session();
                    self.toast("Percakapan diringkas");
                }
                Ok(_) => self.error("Ringkasan kosong; percakapan tidak diubah."),
                Err(e) => self.error(e),
            }
            return;
        }

        match result {
            Ok(calls) if !calls.is_empty() => {
                self.session.messages.push(ChatMessage::assistant_with_calls(text.clone(), calls.clone()));
                if !text.trim().is_empty() {
                    self.push_item(Item::Assistant(text));
                }
                for c in &calls {
                    self.push_item(Item::Tool { id: c.id.clone(), title: tools::describe(c).title, status: ToolStatus::Pending, output: String::new() });
                }
                self.save_session();
                self.rounds += 1;
                self.tools_turn = Some(ToolTurn { calls, idx: 0 });
                self.advance_tools();
            }
            Ok(_) => {
                if !text.trim().is_empty() {
                    self.session.messages.push(ChatMessage::assistant(text.clone()));
                    self.push_item(Item::Assistant(text));
                    self.save_session();
                }
            }
            Err(e) => {
                if !text.trim().is_empty() {
                    self.session.messages.push(ChatMessage::assistant(text.clone()));
                    self.push_item(Item::Assistant(text));
                    self.save_session();
                } else if self.session.messages.last().map(|m| m.role == Role::User).unwrap_or(false) {
                    // jawaban kosong: batalkan pesan terakhir dan kembalikan ke kotak input agar bisa dicoba lagi
                    let last = self.session.messages.pop().expect("ada pesan terakhir");
                    if let Some(Item::User(_)) = self.items.last() {
                        self.items.pop();
                        self.cache.pop();
                    }
                    self.input.set(&last.content);
                    if self.session.messages.is_empty() {
                        // tidak ada pesan tersisa: hapus berkas sesi yang sempat tersimpan dan batalkan judul otomatis
                        let _ = session::delete(&self.session.id);
                        self.session.reset_auto_title(&last.content);
                    } else {
                        self.save_session();
                    }
                }
                self.error(e);
            }
        }
    }

    // ---------- agen: tool + izin ----------

    pub fn tools_enabled(&self) -> bool {
        self.cfg.tools != Some(false)
    }

    pub fn busy(&self) -> bool {
        self.generating || self.tools_turn.is_some()
    }

    fn set_tool_item(&mut self, id: &str, status: ToolStatus, output: Option<String>) {
        for it in self.items.iter_mut().rev() {
            if let Item::Tool { id: iid, status: st, output: out, .. } = it {
                if iid == id {
                    *st = status;
                    if let Some(o) = output {
                        *out = o;
                    }
                    return;
                }
            }
        }
    }

    /// Catat hasil tool ke riwayat + tampilan (tanpa memajukan giliran).
    fn push_tool_result(&mut self, call: &ToolCall, text: &str, is_error: bool, status: ToolStatus) {
        self.session.messages.push(ChatMessage::tool_result(call, text, is_error));
        self.set_tool_item(&call.id, status, Some(text.to_string()));
    }

    fn finish_tool_call(&mut self, call: &ToolCall, text: &str, is_error: bool, status: ToolStatus) {
        self.push_tool_result(call, text, is_error, status);
        self.save_session();
        if let Some(t) = self.tools_turn.as_mut() {
            t.idx += 1;
        }
        self.advance_tools();
    }

    /// Proses tool berikutnya: otomatis, tanya izin, atau tolak — sesuai konfigurasi.
    fn advance_tools(&mut self) {
        loop {
            let Some(turn) = self.tools_turn.as_ref() else { return };
            if turn.idx >= turn.calls.len() {
                self.tools_turn = None;
                self.after_tools();
                return;
            }
            let call = turn.calls[turn.idx].clone();
            let Some(info) = tools::info(&call.name) else {
                self.push_tool_result(&call, &format!("Tool \"{}\" tidak dikenal.", call.name), true, ToolStatus::Error);
                self.save_session();
                if let Some(t) = self.tools_turn.as_mut() {
                    t.idx += 1;
                }
                continue;
            };
            match tools::mode_for(&self.cfg, &call.name) {
                Mode::Deny => {
                    self.push_tool_result(&call, "Ditolak oleh pengaturan izin (/permissions).", true, ToolStatus::Denied);
                    self.save_session();
                    if let Some(t) = self.tools_turn.as_mut() {
                        t.idx += 1;
                    }
                }
                Mode::Allow => {
                    self.run_tool(call);
                    return;
                }
                Mode::Ask => {
                    if self.grants.contains(&call.name) {
                        self.run_tool(call);
                    } else {
                        let danger = matches!(info.risk, tools::Risk::Exec) || call.name == "delete_path";
                        self.overlay = Some(Overlay::Permission(PermState {
                            desc: tools::describe(&call),
                            can_always: info.risk != tools::Risk::Exec,
                            danger,
                            call,
                        }));
                    }
                    return;
                }
            }
        }
    }

    fn run_tool(&mut self, call: ToolCall) {
        self.set_tool_item(&call.id, ToolStatus::Running, None);
        let (tx, root, turn) = (self.tx.clone(), self.root.clone(), self.turn_id);
        self.tool_handle = Some(tokio::spawn(async move {
            let outcome = tools::execute(&call, &root).await;
            let _ = tx.send(AppEvent::ToolResult { turn, outcome });
        }));
    }

    fn resolve_permission(&mut self, p: PermState, d: Decision) {
        match d {
            Decision::Once => self.run_tool(p.call),
            Decision::Always => {
                self.grants.insert(p.call.name.clone());
                self.toast(format!("{}: diizinkan selama sesi ini", p.call.name));
                self.run_tool(p.call);
            }
            Decision::Deny => self.finish_tool_call(&p.call, DENIED_TEXT, true, ToolStatus::Denied),
        }
    }

    fn after_tools(&mut self) {
        if self.rounds >= tools::MAX_ROUNDS {
            self.notice(format!("Berhenti: batas {} putaran tool tercapai. Kirim pesan lagi untuk melanjutkan.", tools::MAX_ROUNDS));
            return;
        }
        self.start_generation(GenKind::Normal);
    }

    /// Hentikan giliran tool; semua panggilan yang belum selesai dicatat "dibatalkan" agar riwayat tetap valid.
    fn cancel_tool_turn(&mut self) {
        self.turn_id += 1;
        if let Some(h) = self.tool_handle.take() {
            h.abort();
        }
        if matches!(self.overlay, Some(Overlay::Permission(_))) {
            self.overlay = None;
        }
        if let Some(turn) = self.tools_turn.take() {
            let pending: Vec<ToolCall> = turn.calls[turn.idx.min(turn.calls.len())..].to_vec();
            for call in pending {
                self.push_tool_result(&call, CANCELLED_TEXT, true, ToolStatus::Denied);
            }
            self.save_session();
            self.notice("Aksi dihentikan.");
        }
    }

    pub fn save_session(&mut self) {
        if self.session.messages.is_empty() {
            return;
        }
        if let Err(e) = session::save(&mut self.session) {
            self.error(format!("Gagal menyimpan riwayat: {e}"));
        }
    }

    // ---------- input terminal ----------

    pub fn on_term(&mut self, ev: Event) {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => self.on_key(k),
            Event::Paste(s) => self.on_paste(&s),
            _ => {}
        }
    }

    fn on_paste(&mut self, s: &str) {
        match self.overlay.as_mut() {
            Some(Overlay::Prompt(p)) => {
                p.input.insert_str(&s.replace('\n', " "));
            }
            Some(Overlay::Picker(p)) => p.filter.insert_str(&s.replace('\n', " ")),
            Some(_) => {}
            None => {
                self.input.insert_str(s);
                self.after_input_change();
            }
        }
    }

    fn on_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && k.code == KeyCode::Char('c') {
            self.abort_generation();
            self.quit = true;
            return;
        }
        if self.overlay.is_some() {
            self.on_key_overlay(k);
            return;
        }
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);

        // palet
        if let Some(items) = self.palette() {
            let n = items.len();
            match k.code {
                KeyCode::Up => {
                    self.palette_sel = (self.palette_sel + n - 1) % n;
                    return;
                }
                KeyCode::Down => {
                    self.palette_sel = (self.palette_sel + 1) % n;
                    return;
                }
                KeyCode::Tab => {
                    let c = &items[self.palette_sel.min(n - 1)];
                    self.input.set(&format!("/{} ", c.name));
                    self.after_input_change();
                    return;
                }
                KeyCode::Esc => {
                    // teks "/xyz" hanyalah awalan command; menutup palet sekaligus mengosongkannya
                    self.input.clear();
                    self.after_input_change();
                    return;
                }
                KeyCode::Enter if !alt && !shift => {
                    let c = items[self.palette_sel.min(n - 1)].clone();
                    if is_required_arg(&c.args_hint) {
                        self.input.set(&format!("/{} ", c.name));
                        self.after_input_change();
                    } else {
                        self.input.clear();
                        self.after_input_change();
                        self.run_command(&c.name, "");
                    }
                    return;
                }
                _ => {}
            }
        }

        match k.code {
            KeyCode::Esc => {
                if self.generating {
                    self.abort_generation();
                    self.notice("Jawaban dihentikan.");
                } else if self.tools_turn.is_some() {
                    self.abort_generation();
                }
            }
            KeyCode::Enter if alt || shift => {
                self.input.insert_char('\n');
                self.after_input_change();
            }
            KeyCode::Char('j') if ctrl => {
                self.input.insert_char('\n');
                self.after_input_change();
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Char('d') if ctrl && self.input.is_empty() => self.quit = true,
            KeyCode::Char('u') if ctrl => {
                self.input.kill_to_line_start();
                self.after_input_change();
            }
            KeyCode::Char('w') if ctrl => {
                self.input.delete_word_back();
                self.after_input_change();
            }
            KeyCode::Char('a') if ctrl => self.input.home(),
            KeyCode::Char('e') if ctrl => self.input.end(),
            KeyCode::Char(c) if !ctrl && !alt => {
                self.input.insert_char(c);
                self.after_input_change();
            }
            KeyCode::Backspace => {
                self.input.backspace();
                self.after_input_change();
            }
            KeyCode::Delete => {
                self.input.delete();
                self.after_input_change();
            }
            KeyCode::Left => self.input.left(),
            KeyCode::Right => self.input.right(),
            KeyCode::Home => self.input.home(),
            KeyCode::End => {
                if self.input.is_empty() {
                    self.scroll_back = 0;
                } else {
                    self.input.end();
                }
            }
            KeyCode::Up => {
                if self.input.is_empty() || !self.input.up(self.input_w) {
                    self.scroll_back = self.scroll_back.saturating_add(1);
                }
            }
            KeyCode::Down => {
                if self.input.is_empty() || !self.input.down(self.input_w) {
                    self.scroll_back = self.scroll_back.saturating_sub(1);
                }
            }
            KeyCode::PageUp => self.scroll_back = self.scroll_back.saturating_add(self.view_h.saturating_sub(2).max(1)),
            KeyCode::PageDown => self.scroll_back = self.scroll_back.saturating_sub(self.view_h.saturating_sub(2).max(1)),
            _ => {}
        }
    }

    // ---------- kirim ----------

    fn submit(&mut self) {
        let text = self.input.text();
        if text.trim().is_empty() {
            return;
        }
        if text.starts_with('/') {
            let (name, args) = commands::split_command(&text).unwrap_or_default();
            let name = commands::canonical(&name);
            if self.commands.iter().any(|c| c.name == name) {
                self.input.clear();
                self.after_input_change();
                self.run_command(&name, &args);
            } else {
                self.error(format!("Command /{name} tidak dikenal. Ketik / untuk melihat daftar (awali dengan spasi untuk mengirim sebagai pesan)."));
            }
            return;
        }
        if self.busy() {
            self.toast("Tunggu selesai (Esc untuk berhenti)");
            return;
        }
        self.input.clear();
        self.after_input_change();
        self.send_prompt(text.trim().to_string());
    }

    /// Provider + model + kunci yang siap dipakai; bila belum, tampilkan petunjuk dan kembalikan None.
    fn target(&mut self) -> Option<(ProviderDef, String, Option<String>)> {
        let Some(def) = self.provider.clone() else {
            self.notice("Belum ada provider. Ketik /connect untuk menambahkan.");
            return None;
        };
        let Some(model) = self.model.clone() else {
            self.notice(format!("Belum memilih model untuk {}. Ketik /models.", def.name));
            return None;
        };
        let key = config::resolve_key(&def, &self.auth);
        if def.needs_key && key.is_none() {
            self.error(format!("Belum ada kunci API untuk {}. Ketik /connect.", def.name));
            return None;
        }
        Some((def, model, key))
    }

    pub fn send_prompt(&mut self, text: String) {
        if self.busy() {
            self.toast("Tunggu selesai (Esc untuk berhenti)");
            return;
        }
        let Some((def, model, _)) = self.target() else {
            self.input.set(&text);
            return;
        };
        self.redo.clear();
        self.rounds = 0;
        self.session.messages.push(ChatMessage::user(text.clone()));
        self.push_item(Item::User(text));
        self.session.provider = Some(def.id);
        self.session.model = Some(model);
        self.session.auto_title();
        self.save_session();
        self.start_generation(GenKind::Normal);
    }

    /// Mulai satu putaran streaming ke model (dipakai untuk pesan baru, lanjutan setelah tool, retry, compact).
    fn start_generation(&mut self, kind: GenKind) {
        let Some((def, model, key)) = self.target() else { return };
        self.gen_id += 1;
        self.generating = true;
        self.stream.clear();
        self.gen_kind = kind;
        let gen = self.gen_id;
        let tools_on = kind == GenKind::Normal && self.tools_enabled();
        let system = if tools_on { Some(tools::system_prompt(&self.root, self.cfg.system.as_deref())) } else { self.cfg.system.clone() };
        let messages = match kind {
            GenKind::Normal => self.session.messages.clone(),
            GenKind::Compact => vec![ChatMessage::user(format!(
                "Ringkas percakapan berikut menjadi catatan padat dalam bahasa yang sama: poin penting, keputusan, file/folder yang dibuat atau diubah, dan tugas yang tersisa. Jangan menambah hal baru.\n\n{}",
                session::transcript(&self.session.messages)
            ))],
        };
        let req = Request {
            def,
            key,
            model,
            system,
            messages,
            max_tokens: self.cfg.max_tokens.unwrap_or(4096),
            tools: if tools_on { tools::specs() } else { Vec::new() },
        };
        let (tx, client) = (self.tx.clone(), self.client.clone());
        self.handle = Some(tokio::spawn(async move {
            let tx2 = tx.clone();
            let r = provider::stream_chat(&client, &req, move |t| {
                let _ = tx2.send(AppEvent::Delta { gen, text: t });
            })
            .await;
            let _ = tx.send(AppEvent::GenDone { gen, result: r.map_err(|e| e.0) });
        }));
    }

    pub fn abort_generation(&mut self) {
        if self.generating {
            if let Some(h) = self.handle.take() {
                h.abort();
            }
            self.gen_id += 1; // abaikan event susulan
            if self.gen_kind == GenKind::Compact {
                self.generating = false;
                self.stream.clear();
                self.gen_kind = GenKind::Normal;
                self.toast("Peringkasan dibatalkan");
            } else {
                self.finish_generation(Ok(Vec::new()));
            }
        }
        if self.tools_turn.is_some() {
            self.cancel_tool_turn();
        }
    }

    /// Ringkasan sesi untuk dicetak setelah keluar (seperti opencode): (judul, id).
    pub fn exit_summary(&self) -> Option<(String, String)> {
        if self.session.messages.is_empty() {
            None
        } else {
            Some((self.session.title.clone(), self.session.id.clone()))
        }
    }

    // ---------- command ----------

    pub fn run_command(&mut self, name: &str, args: &str) {
        let canon = commands::canonical(name);
        let name = canon.as_str();
        if self.busy() && matches!(name, "undo" | "redo" | "retry" | "compact" | "clear" | "delete") {
            self.toast("Tunggu selesai atau tekan Esc dulu");
            return;
        }
        match name {
            "help" => self.overlay = Some(Overlay::Help),
            "exit" => {
                self.abort_generation();
                self.quit = true;
            }
            "new" => {
                self.abort_generation();
                self.session = Session::new();
                self.redo.clear();
                self.rebuild_items();
            }
            "rename" => {
                let t = args.trim();
                if t.is_empty() {
                    self.notice("Pemakaian: /rename <judul baru>");
                } else {
                    self.session.title = truncate_chars(t, 80);
                    if !self.session.messages.is_empty() {
                        self.save_session();
                    }
                    self.toast(format!("Diganti: {}", self.session.title));
                }
            }
            "delete" => {
                self.overlay = Some(Overlay::Confirm {
                    text: format!("Hapus percakapan \"{}\" secara permanen?", truncate_chars(&self.session.title, 40)),
                    action: ConfirmAction::DeleteSession,
                })
            }
            "clear" => {
                self.overlay = Some(Overlay::Confirm {
                    text: "Kosongkan semua pesan di percakapan ini?".into(),
                    action: ConfirmAction::ClearSession,
                })
            }
            "copy" => self.copy_last(args.trim()),
            "sessions" => self.open_sessions(),
            "connect" => self.open_connect(),
            "disconnect" => self.open_disconnect(),
            "providers" => self.open_providers(),
            "models" => match self.provider.clone() {
                Some(def) => self.open_models(def),
                None => self.notice("Pilih provider dulu: /connect atau /providers."),
            },
            "undo" => self.undo(),
            "redo" => self.redo_last(),
            "retry" => self.retry(),
            "compact" => self.compact(),
            "export" => self.export(),
            "info" => self.info(),
            "details" => {
                self.show_details = !self.show_details;
                self.toast(if self.show_details { "Detail hasil tool: tampil" } else { "Detail hasil tool: sembunyi" });
            }
            "theme" => self.open_theme(),
            "tools" => {
                let now = !self.tools_enabled();
                self.cfg.tools = Some(now);
                if let Err(e) = config::save_config(&self.cfg) {
                    self.error(format!("Gagal menyimpan pengaturan: {e}"));
                }
                self.toast(if now { "Tool aktif: ZVX boleh meminta izin untuk bertindak" } else { "Tool nonaktif: hanya mengobrol" });
            }
            "permissions" => self.open_permissions(0),
            "pwd" => {
                let d = self.root.display().to_string();
                self.notice(format!("Folder kerja: {d}"));
            }
            other => {
                let Some(cmd) = self.commands.iter().find(|c| c.name == other).cloned() else {
                    self.error(format!("Command /{other} tidak dikenal."));
                    return;
                };
                if let CmdKind::Custom(path) = cmd.kind {
                    self.run_custom(other.to_string(), path, args.to_string());
                }
            }
        }
    }

    // ---------- command riwayat / info ----------

    fn after_history_edit(&mut self) {
        self.rebuild_items();
        if self.session.messages.is_empty() {
            let _ = session::delete(&self.session.id);
        } else {
            self.save_session();
        }
    }

    fn undo(&mut self) {
        let Some(i) = self.session.messages.iter().rposition(|m| m.role == Role::User) else {
            self.notice("Tidak ada pesan untuk dibatalkan.");
            return;
        };
        let removed = self.session.messages.split_off(i);
        self.redo.push(removed);
        self.after_history_edit();
        self.toast("Pesan terakhir dibatalkan (/redo memulihkan; file yang sudah diubah tidak dikembalikan)");
    }

    fn redo_last(&mut self) {
        let Some(mut msgs) = self.redo.pop() else {
            self.notice("Tidak ada yang bisa dipulihkan.");
            return;
        };
        self.session.messages.append(&mut msgs);
        self.after_history_edit();
        self.toast("Dipulihkan");
    }

    fn retry(&mut self) {
        let Some(i) = self.session.messages.iter().rposition(|m| m.role == Role::User) else {
            self.notice("Belum ada pesan untuk diulang.");
            return;
        };
        self.session.messages.truncate(i + 1);
        self.redo.clear();
        self.rounds = 0;
        self.rebuild_items();
        self.save_session();
        self.start_generation(GenKind::Normal);
    }

    fn compact(&mut self) {
        if self.session.messages.len() < 2 {
            self.notice("Percakapan terlalu pendek untuk diringkas.");
            return;
        }
        self.toast("Meringkas…");
        self.start_generation(GenKind::Compact);
    }

    fn export(&mut self) {
        if self.session.messages.is_empty() {
            self.notice("Belum ada percakapan untuk diekspor.");
            return;
        }
        let short: String = self.session.id.chars().take(8).collect();
        let mut path = self.root.join(format!("zvx-{short}.md"));
        let mut n = 2;
        while path.exists() {
            path = self.root.join(format!("zvx-{short}-{n}.md"));
            n += 1;
        }
        let model = match (&self.provider, &self.model) {
            (Some(d), Some(m)) => format!("{}/{}", d.id, m),
            _ => "-".to_string(),
        };
        let body = format!("# {}\n\n_Model: {}_\n\n{}", self.session.title, model, session::transcript(&self.session.messages));
        match std::fs::write(&path, body) {
            Ok(()) => self.notice(format!("Diekspor ke {}", path.display())),
            Err(e) => self.error(format!("Gagal mengekspor: {e}")),
        }
    }

    fn info(&mut self) {
        let model = match (&self.provider, &self.model) {
            (Some(d), Some(m)) => format!("{}/{}", d.id, m),
            (Some(d), None) => format!("{} (belum pilih model)", d.id),
            _ => "belum ada provider".to_string(),
        };
        let perms: Vec<String> = tools::TOOLS.iter().map(|t| format!("{}={}", t.name, tools::mode_for(&self.cfg, t.name).label())).collect();
        let text = format!(
            "Sesi: {}\nID: {}\nModel: {}\nPesan: {}\nFolder kerja: {}\nTool: {}\nIzin: {}\nLanjutkan nanti: zvx -s {}",
            self.session.title,
            self.session.id,
            model,
            self.session.messages.len(),
            self.root.display(),
            if self.tools_enabled() { "aktif" } else { "nonaktif" },
            perms.join(", "),
            self.session.id
        );
        self.notice(text);
    }

    fn open_theme(&mut self) {
        let cur = self.th.name;
        let items: Vec<PickItem> = super::theme::THEMES
            .iter()
            .map(|t| PickItem { label: t.1.to_string(), detail: if t.0 == cur { "✓ aktif".into() } else { String::new() }, value: t.0.to_string(), manual: false })
            .collect();
        let sel = items.iter().position(|i| i.value == cur).unwrap_or(0);
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Tema warna".into(),
            kind: PickerKind::Theme,
            items,
            filter: TextBuf::new(),
            sel,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: String::new(),
        }));
    }

    fn open_permissions(&mut self, sel: usize) {
        let items: Vec<PickItem> = tools::TOOLS
            .iter()
            .map(|t| PickItem {
                label: format!("{} ({})", t.label, t.name),
                detail: tools::mode_for(&self.cfg, t.name).label().to_string(),
                value: t.name.to_string(),
                manual: false,
            })
            .collect();
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Izin tool · Enter mengganti mode".into(),
            kind: PickerKind::Permissions,
            items,
            filter: TextBuf::new(),
            sel,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: String::new(),
        }));
    }

    fn open_disconnect(&mut self) {
        let all = config::all_providers(&self.cfg);
        let items: Vec<PickItem> = self
            .auth
            .keys
            .keys()
            .map(|id| PickItem {
                label: all.iter().find(|d| &d.id == id).map(|d| d.name.clone()).unwrap_or_else(|| id.clone()),
                detail: "auth.toml".into(),
                value: id.clone(),
                manual: false,
            })
            .collect();
        if items.is_empty() {
            self.notice("Tidak ada kunci tersimpan di auth.toml (kunci dari variabel lingkungan tidak bisa dihapus dari sini).");
            return;
        }
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Hapus kunci API".into(),
            kind: PickerKind::Disconnect,
            items,
            filter: TextBuf::new(),
            sel: 0,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: String::new(),
        }));
    }

    fn run_custom(&mut self, name: String, path: std::path::PathBuf, args: String) {
        let msgs: Vec<(String, String)> = self
            .session
            .messages
            .iter()
            .map(|m| (match m.role { Role::User => "user", Role::Assistant => "assistant", Role::Tool => "tool" }.to_string(), m.content.clone()))
            .collect();
        let (prov, model) = (self.provider.as_ref().map(|d| d.id.clone()), self.model.clone());
        let (sid, title) = (self.session.id.clone(), self.session.title.clone());
        let tx = self.tx.clone();
        self.toast(format!("Menjalankan /{name}…"));
        tokio::spawn(async move {
            let input = CustomInput {
                args: &args,
                provider: prov.as_deref(),
                model: model.as_deref(),
                session_id: &sid,
                title: &title,
                messages: msgs.iter().map(|(r, c)| (r.as_str(), c.as_str())).collect(),
            };
            let result = commands::run_custom(&path, &input).await.map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::Custom { name, result });
        });
    }

    fn copy_last(&mut self, arg: &str) {
        let last = self.session.messages.iter().rev().find(|m| m.role == Role::Assistant).map(|m| m.content.clone());
        let Some(text) = last else {
            self.notice("Belum ada jawaban untuk disalin.");
            return;
        };
        let payload = if arg == "kode" || arg == "code" {
            match clipboard::last_code_block(&text) {
                Some(c) => c,
                None => {
                    self.notice("Jawaban terakhir tidak punya blok kode.");
                    return;
                }
            }
        } else {
            text
        };
        match clipboard::copy(&payload) {
            Ok(via) => self.toast(format!("Disalin ({via})")),
            Err(e) => self.error(e),
        }
    }

    fn open_sessions(&mut self) {
        let metas = session::list();
        let now = now_secs();
        let items = metas
            .iter()
            .map(|m| PickItem {
                label: m.title.clone(),
                detail: format!(
                    "{} · {} pesan{}",
                    rel_time(m.updated_at, now),
                    m.count,
                    m.model.as_ref().map(|x| format!(" · {x}")).unwrap_or_default()
                ),
                value: m.id.clone(),
                manual: false,
            })
            .collect();
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Riwayat percakapan".into(),
            kind: PickerKind::Sessions,
            items,
            filter: TextBuf::new(),
            sel: 0,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: "Belum ada riwayat tersimpan.".into(),
        }));
    }

    fn open_connect(&mut self) {
        let mut items: Vec<PickItem> = config::all_providers(&self.cfg)
            .into_iter()
            .map(|d| PickItem {
                detail: if config::is_connected(&d, &self.auth) { format!("terhubung · {}", config::key_source(&d, &self.auth)) } else { "perlu kunci".to_string() },
                label: d.name.clone(),
                value: d.id,
                manual: false,
            })
            .collect();
        items.push(PickItem { label: "URL kustom (kompatibel OpenAI)…".into(), detail: "server sendiri / provider lain".into(), value: "__custom__".into(), manual: false });
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Hubungkan provider".into(),
            kind: PickerKind::Connect,
            items,
            filter: TextBuf::new(),
            sel: 0,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: String::new(),
        }));
    }

    fn open_providers(&mut self) {
        let items: Vec<PickItem> = config::all_providers(&self.cfg)
            .into_iter()
            .filter(|d| config::is_connected(d, &self.auth))
            .map(|d| PickItem {
                detail: if self.provider.as_ref().map(|p| p.id == d.id).unwrap_or(false) { "✓ aktif".into() } else { config::key_source(&d, &self.auth).to_string() },
                label: d.name.clone(),
                value: d.id,
                manual: false,
            })
            .collect();
        if items.is_empty() {
            self.notice("Belum ada provider terhubung. Ketik /connect.");
            return;
        }
        self.overlay = Some(Overlay::Picker(Picker {
            title: "Provider aktif".into(),
            kind: PickerKind::Providers,
            items,
            filter: TextBuf::new(),
            sel: 0,
            loading: false,
            error: None,
            allow_manual: false,
            empty_text: String::new(),
        }));
    }

    fn open_models(&mut self, def: ProviderDef) {
        let key = config::resolve_key(&def, &self.auth);
        self.overlay = Some(Overlay::Picker(Picker {
            title: format!("Model — {}", def.name),
            kind: PickerKind::Models(def.id.clone()),
            items: Vec::new(),
            filter: TextBuf::new(),
            sel: 0,
            loading: true,
            error: None,
            allow_manual: true,
            empty_text: "Provider tidak mengembalikan daftar model. Ketik ID model secara manual.".into(),
        }));
        let (tx, client) = (self.tx.clone(), self.client.clone());
        tokio::spawn(async move {
            let r = provider::list_models(&client, &def, key.as_deref()).await.map_err(|e| e.0);
            let _ = tx.send(AppEvent::Models { provider_id: def.id.clone(), result: r });
        });
    }

    // ---------- overlay ----------

    fn on_key_overlay(&mut self, k: KeyEvent) {
        let overlay = self.overlay.take();
        match overlay {
            Some(Overlay::Help) => {
                if matches!(k.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                    return;
                }
                self.overlay = Some(Overlay::Help);
            }
            Some(Overlay::Confirm { text, action }) => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.apply_confirm(action),
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {}
                _ => self.overlay = Some(Overlay::Confirm { text, action }),
            },
            Some(Overlay::Permission(p)) => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.resolve_permission(p, Decision::Once),
                KeyCode::Char('a') | KeyCode::Char('A') if p.can_always => self.resolve_permission(p, Decision::Always),
                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => self.resolve_permission(p, Decision::Deny),
                _ => self.overlay = Some(Overlay::Permission(p)),
            },
            Some(Overlay::Prompt(mut p)) => match k.code {
                KeyCode::Esc => {}
                KeyCode::Enter => self.submit_prompt(p),
                KeyCode::Backspace => {
                    p.input.backspace();
                    self.overlay = Some(Overlay::Prompt(p));
                }
                KeyCode::Left => {
                    p.input.left();
                    self.overlay = Some(Overlay::Prompt(p));
                }
                KeyCode::Right => {
                    p.input.right();
                    self.overlay = Some(Overlay::Prompt(p));
                }
                KeyCode::Char('u') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                    p.input.clear();
                    self.overlay = Some(Overlay::Prompt(p));
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    p.input.insert_char(c);
                    self.overlay = Some(Overlay::Prompt(p));
                }
                _ => self.overlay = Some(Overlay::Prompt(p)),
            },
            Some(Overlay::Picker(mut p)) => match k.code {
                KeyCode::Esc => {}
                KeyCode::Up => {
                    let n = p.visible().len();
                    if n > 0 {
                        p.sel = (p.sel + n - 1) % n;
                    }
                    self.overlay = Some(Overlay::Picker(p));
                }
                KeyCode::Down => {
                    let n = p.visible().len();
                    if n > 0 {
                        p.sel = (p.sel + 1) % n;
                    }
                    self.overlay = Some(Overlay::Picker(p));
                }
                KeyCode::PageUp => {
                    p.sel = p.sel.saturating_sub(8);
                    self.overlay = Some(Overlay::Picker(p));
                }
                KeyCode::PageDown => {
                    let n = p.visible().len();
                    p.sel = (p.sel + 8).min(n.saturating_sub(1));
                    self.overlay = Some(Overlay::Picker(p));
                }
                KeyCode::Backspace => {
                    p.filter.backspace();
                    p.sel = 0;
                    self.overlay = Some(Overlay::Picker(p));
                }
                KeyCode::Enter => {
                    let vis = p.visible();
                    match vis.get(p.sel.min(vis.len().saturating_sub(1))).cloned() {
                        Some(item) => self.apply_pick(p.kind.clone(), item),
                        None => self.overlay = Some(Overlay::Picker(p)),
                    }
                }
                KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => {
                    p.filter.insert_char(c);
                    p.sel = 0;
                    self.overlay = Some(Overlay::Picker(p));
                }
                _ => self.overlay = Some(Overlay::Picker(p)),
            },
            None => {}
        }
    }

    fn apply_confirm(&mut self, action: ConfirmAction) {
        match action {
            ConfirmAction::DeleteSession => {
                self.abort_generation();
                let _ = session::delete(&self.session.id);
                self.session = Session::new();
                self.rebuild_items();
                self.toast("Percakapan dihapus");
            }
            ConfirmAction::ClearSession => {
                self.session.messages.clear();
                let exists = session::load(&self.session.id).is_ok();
                if exists {
                    let _ = session::save(&mut self.session);
                }
                self.rebuild_items();
                self.toast("Percakapan dikosongkan");
            }
        }
    }

    fn apply_pick(&mut self, kind: PickerKind, item: PickItem) {
        match kind {
            PickerKind::Sessions => match session::load(&item.value) {
                Ok(s) => {
                    self.abort_generation();
                    self.session = s;
                    self.rebuild_items();
                    let all = config::all_providers(&self.cfg);
                    if let (Some(p), Some(m)) = (self.session.provider.clone(), self.session.model.clone()) {
                        if let Some(d) = all.into_iter().find(|d| d.id == p) {
                            self.provider = Some(d);
                            self.model = Some(m);
                        }
                    }
                }
                Err(e) => self.error(e.to_string()),
            },
            PickerKind::Models(pid) => {
                if let Some(d) = config::find_provider(&self.cfg, &pid) {
                    self.set_active(d, Some(item.value.clone()));
                    self.toast(format!("Model: {}/{}", pid, item.value));
                }
            }
            PickerKind::Providers => {
                if let Some(d) = config::find_provider(&self.cfg, &item.value) {
                    self.activate_provider(d);
                }
            }
            PickerKind::Theme => {
                self.cfg.theme = Some(item.value.clone());
                if let Err(e) = config::save_config(&self.cfg) {
                    self.error(format!("Gagal menyimpan pengaturan: {e}"));
                }
                self.th = Theme::named(&item.value);
                self.cache = vec![None; self.items.len()];
                self.toast(format!("Tema: {}", item.label));
            }
            PickerKind::Permissions => {
                let next = tools::mode_for(&self.cfg, &item.value).next();
                self.cfg.permission.insert(item.value.clone(), next.as_str().to_string());
                if let Err(e) = config::save_config(&self.cfg) {
                    self.error(format!("Gagal menyimpan pengaturan: {e}"));
                }
                let idx = tools::TOOLS.iter().position(|t| t.name == item.value).unwrap_or(0);
                self.open_permissions(idx);
            }
            PickerKind::Disconnect => match config::remove_key(&item.value) {
                Ok(_) => {
                    self.reload_config();
                    self.toast(format!("Kunci {} dihapus", item.label));
                }
                Err(e) => self.error(format!("Gagal menghapus kunci: {e}")),
            },
            PickerKind::Connect => {
                if item.value == "__custom__" {
                    self.overlay = Some(Overlay::Prompt(PromptState {
                        title: "Provider kustom (1/3)".into(),
                        hint: "Nama provider, mis. Server Kampus".into(),
                        input: TextBuf::new(),
                        masked: false,
                        step: PromptStep::CustomName,
                    }));
                } else if let Some(d) = config::find_provider(&self.cfg, &item.value) {
                    if !d.needs_key || config::resolve_key(&d, &self.auth).is_some() {
                        self.activate_provider(d);
                    } else {
                        self.overlay = Some(Overlay::Prompt(PromptState {
                            title: format!("Kunci API {}", d.name),
                            hint: "Tempel kunci (tidak ditampilkan). Disimpan di auth.toml dengan izin 600.".into(),
                            input: TextBuf::new(),
                            masked: true,
                            step: PromptStep::ApiKey(d),
                        }));
                    }
                }
            }
        }
    }

    /// Jadikan provider aktif; bila model tersimpan untuk provider ini pakai itu, kalau tidak buka daftar model.
    fn activate_provider(&mut self, d: ProviderDef) {
        let keep = self.cfg.default_provider.as_deref() == Some(d.id.as_str()) && self.cfg.default_model.is_some();
        if keep {
            let m = self.cfg.default_model.clone();
            self.set_active(d.clone(), m);
            self.toast(format!("Provider: {}", d.name));
        } else {
            self.set_active(d.clone(), None);
            self.open_models(d);
        }
    }

    fn submit_prompt(&mut self, p: PromptState) {
        let text = p.input.text().trim().to_string();
        match p.step.clone() {
            PromptStep::ApiKey(def) => {
                if text.is_empty() {
                    self.toast("Kunci kosong — dibatalkan");
                    return;
                }
                if let Err(e) = config::set_key(&def.id, &text) {
                    self.error(format!("Gagal menyimpan kunci: {e}"));
                    return;
                }
                self.reload_config();
                self.notice(format!("Kunci {} tersimpan.", def.name));
                self.set_active(def.clone(), None);
                self.open_models(def);
            }
            PromptStep::CustomName => {
                if text.is_empty() {
                    self.toast("Nama kosong — dibatalkan");
                    return;
                }
                self.overlay = Some(Overlay::Prompt(PromptState {
                    title: "Provider kustom (2/3)".into(),
                    hint: "URL dasar API, mis. http://localhost:8080/v1".into(),
                    input: TextBuf::new(),
                    masked: false,
                    step: PromptStep::CustomUrl { name: text },
                }));
            }
            PromptStep::CustomUrl { name } => {
                if !(text.starts_with("http://") || text.starts_with("https://")) {
                    self.toast("URL harus diawali http:// atau https://");
                    self.overlay = Some(Overlay::Prompt(p));
                    return;
                }
                self.overlay = Some(Overlay::Prompt(PromptState {
                    title: "Provider kustom (3/3)".into(),
                    hint: "Kunci API (kosongkan bila server tidak memerlukan)".into(),
                    input: TextBuf::new(),
                    masked: true,
                    step: PromptStep::CustomKey { name, url: text },
                }));
            }
            PromptStep::CustomKey { name, url } => {
                let mut id = slug(&name);
                if id.is_empty() {
                    id = "kustom".into();
                }
                if crate::presets::find_preset(&id).is_some() {
                    id.push_str("-kustom");
                }
                let def = config::custom_provider(&id, &name, &url, Kind::Openai, !text.is_empty());
                if let Err(e) = config::upsert_provider(def.clone()) {
                    self.error(format!("Gagal menyimpan provider: {e}"));
                    return;
                }
                if !text.is_empty() {
                    if let Err(e) = config::set_key(&id, &text) {
                        self.error(format!("Gagal menyimpan kunci: {e}"));
                        return;
                    }
                }
                self.reload_config();
                self.notice(format!("Provider \"{name}\" ditambahkan ({id})."));
                self.set_active(def.clone(), None);
                self.open_models(def);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct Harness {
        app: App,
        _rx: UnboundedReceiver<AppEvent>,
        _dir: tempfile::TempDir,
        _g: std::sync::MutexGuard<'static, ()>,
    }

    fn harness() -> Harness {
        let g = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("ZVX_CONFIG_DIR", dir.path().join("cfg"));
        std::env::set_var("ZVX_DATA_DIR", dir.path().join("data"));
        for v in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "OPENROUTER_API_KEY", "GROQ_API_KEY", "TOGETHER_API_KEY", "MISTRAL_API_KEY", "DEEPSEEK_API_KEY", "XAI_API_KEY"] {
            std::env::remove_var(v);
        }
        let (tx, rx) = unbounded_channel();
        let app = App::new(RunOptions { continue_last: false, session: None, model: None }, tx);
        Harness { app, _rx: rx, _dir: dir, _g: g }
    }

    impl Harness {
        /// Folder kerja sementara untuk tool.
        fn work(&mut self) -> PathBuf {
            let w = self._dir.path().join("work");
            std::fs::create_dir_all(&w).unwrap();
            let w = w.canonicalize().unwrap();
            self.app.root = w.clone();
            w
        }

        /// Tunggu sampai satu hasil tool tiba lalu proses (event lain, mis. dari task jaringan basi, diabaikan).
        async fn pump_tool(&mut self) {
            loop {
                let ev = tokio::time::timeout(std::time::Duration::from_secs(15), self._rx.recv()).await.expect("tool tidak selesai").expect("kanal");
                if matches!(ev, AppEvent::ToolResult { .. }) {
                    self.app.on_event(ev);
                    return;
                }
            }
        }

        /// Kirim prompt (provider palsu) lalu "balas" model dengan permintaan tool.
        fn model_asks(&mut self, text: &str, calls: Vec<ToolCall>) {
            self.app.provider = config::find_provider(&self.app.cfg, "ollama");
            self.app.model = Some("m".into());
            if self.app.session.messages.is_empty() {
                self.app.send_prompt("tolong kerjakan".into());
            } else {
                self.app.start_generation(GenKind::Normal);
            }
            self.app.gen_id += 1; // event dari task jaringan asli menjadi basi
            let gen = self.app.gen_id;
            self.app.on_event(AppEvent::Delta { gen, text: text.into() });
            self.app.on_event(AppEvent::GenDone { gen, result: Ok(calls) });
        }
    }

    fn call(name: &str, args: serde_json::Value) -> ToolCall {
        ToolCall { id: format!("c-{name}-{}", crate::util::now_nanos()), name: name.into(), arguments: args, signature: None }
    }

    fn key(c: KeyCode) -> Event {
        Event::Key(KeyEvent::new(c, KeyModifiers::NONE))
    }
    fn type_text(app: &mut App, s: &str) {
        for c in s.chars() {
            app.on_term(key(KeyCode::Char(c)));
        }
    }

    #[tokio::test]
    async fn slash_opens_palette_and_filters() {
        let mut h = harness();
        type_text(&mut h.app, "/");
        assert_eq!(h.app.palette().unwrap().len(), h.app.commands.len());
        type_text(&mut h.app, "mo");
        let names: Vec<_> = h.app.palette().unwrap().iter().map(|c| c.name.clone()).collect();
        assert_eq!(names[0], "models", "awalan nama didahulukan, cocok deskripsi menyusul: {names:?}");
        h.app.on_term(key(KeyCode::Esc));
        assert!(h.app.palette().is_none());
        assert!(h.app.input.is_empty(), "Esc menutup palet dan membuang awalan /mo");
        type_text(&mut h.app, "/mod"); // mengetik lagi membuka ulang palet
        assert_eq!(h.app.palette().unwrap()[0].name, "models");
        type_text(&mut h.app, "x");
        assert!(h.app.palette().is_none(), "tidak ada command yang cocok dengan /modx");
    }

    #[tokio::test]
    async fn palette_enter_runs_or_completes() {
        let mut h = harness();
        type_text(&mut h.app, "/rena");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.input.text(), "/rename ", "command dengan argumen wajib hanya melengkapi");
        type_text(&mut h.app, "Catatan saya");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.session.title, "Catatan saya");
        assert!(h.app.input.is_empty());

        type_text(&mut h.app, "/hel");
        h.app.on_term(key(KeyCode::Enter));
        assert!(matches!(h.app.overlay, Some(Overlay::Help)));
        h.app.on_term(key(KeyCode::Esc));
        assert!(h.app.overlay.is_none());
    }

    #[tokio::test]
    async fn arrows_move_palette_selection_and_tab_completes() {
        let mut h = harness();
        type_text(&mut h.app, "/");
        h.app.on_term(key(KeyCode::Down));
        h.app.on_term(key(KeyCode::Tab));
        assert_eq!(h.app.input.text(), format!("/{} ", h.app.commands[1].name));
    }

    #[tokio::test]
    async fn sending_without_provider_keeps_text_and_explains() {
        let mut h = harness();
        type_text(&mut h.app, "halo dunia");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.input.text(), "halo dunia");
        assert!(matches!(h.app.items.last(), Some(Item::Notice(t)) if t.contains("/connect")));
        assert!(h.app.session.messages.is_empty());
    }

    #[tokio::test]
    async fn unknown_command_keeps_input_and_reports() {
        let mut h = harness();
        type_text(&mut h.app, "/etc/hosts itu apa");
        h.app.on_term(key(KeyCode::Enter));
        assert!(matches!(h.app.items.last(), Some(Item::Error(t)) if t.contains("tidak dikenal")));
        assert_eq!(h.app.input.text(), "/etc/hosts itu apa");
    }

    #[tokio::test]
    async fn alt_enter_inserts_newline() {
        let mut h = harness();
        type_text(&mut h.app, "a");
        h.app.on_term(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT)));
        type_text(&mut h.app, "b");
        assert_eq!(h.app.input.text(), "a\nb");
    }

    #[tokio::test]
    async fn connect_custom_provider_wizard_persists_config_and_key() {
        let mut h = harness();
        h.app.run_command("connect", "");
        // pilih entri terakhir: URL kustom
        type_text(&mut h.app, "kustom");
        h.app.on_term(key(KeyCode::Enter));
        assert!(matches!(h.app.overlay, Some(Overlay::Prompt(_))));
        type_text(&mut h.app, "Server Kampus");
        h.app.on_term(key(KeyCode::Enter));
        type_text(&mut h.app, "ftp://salah");
        h.app.on_term(key(KeyCode::Enter));
        assert!(matches!(h.app.overlay, Some(Overlay::Prompt(_))), "URL salah tetap di langkah yang sama");
        h.app.on_term(Event::Paste("".into()));
        for _ in 0..11 {
            h.app.on_term(key(KeyCode::Backspace));
        }
        type_text(&mut h.app, "http://localhost:8080/v1/");
        h.app.on_term(key(KeyCode::Enter));
        type_text(&mut h.app, "rahasia-123456");
        h.app.on_term(key(KeyCode::Enter));

        let cfg = config::load_config();
        let def = cfg.providers.iter().find(|p| p.id == "server-kampus").expect("provider tersimpan");
        assert_eq!(def.base_url, "http://localhost:8080/v1");
        assert!(def.needs_key);
        assert_eq!(config::load_auth().keys.get("server-kampus").map(String::as_str), Some("rahasia-123456"));
        assert_eq!(h.app.provider.as_ref().unwrap().id, "server-kampus");
        assert!(matches!(h.app.overlay, Some(Overlay::Picker(Picker { loading: true, .. }))));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(crate::paths::auth_file()).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[tokio::test]
    async fn model_picker_filters_and_accepts_manual_id() {
        let mut h = harness();
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.run_command("models", "");
        h.app.on_event(AppEvent::Models { provider_id: "ollama".into(), result: Ok(vec!["llama3".into(), "qwen2".into()]) });
        type_text(&mut h.app, "qw");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.model.as_deref(), Some("qwen2"));
        assert_eq!(config::load_config().default_model.as_deref(), Some("qwen2"));

        h.app.run_command("models", "");
        h.app.on_event(AppEvent::Models { provider_id: "ollama".into(), result: Err("mati".into()) });
        type_text(&mut h.app, "model-sendiri");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.model.as_deref(), Some("model-sendiri"));
    }

    #[tokio::test]
    async fn sessions_picker_resumes_saved_conversation() {
        let mut h = harness();
        h.app.session.messages.push(ChatMessage::user("pertanyaan lama"));
        h.app.session.messages.push(ChatMessage::assistant("jawaban lama"));
        h.app.session.provider = Some("ollama".into());
        h.app.session.model = Some("llama3".into());
        h.app.session.auto_title();
        h.app.save_session();
        h.app.run_command("new", "");
        assert!(h.app.items.is_empty());
        h.app.run_command("sessions", "");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.items.len(), 2);
        assert_eq!(h.app.session.title, "pertanyaan lama");
        assert_eq!(h.app.model.as_deref(), Some("llama3"));
    }

    #[tokio::test]
    async fn delete_and_clear_require_confirmation() {
        let mut h = harness();
        h.app.session.messages.push(ChatMessage::user("x"));
        h.app.save_session();
        let id = h.app.session.id.clone();
        h.app.run_command("delete", "");
        h.app.on_term(key(KeyCode::Char('n')));
        assert!(session::load(&id).is_ok(), "batal tidak menghapus");
        h.app.run_command("delete", "");
        h.app.on_term(key(KeyCode::Char('y')));
        assert!(session::load(&id).is_err());
        assert!(h.app.session.messages.is_empty());
    }

    #[tokio::test]
    async fn stale_generation_events_are_ignored_and_failure_restores_prompt() {
        let mut h = harness();
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.model = Some("m".into());
        h.app.send_prompt("tolong bantu".into());
        assert!(h.app.generating);
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::Delta { gen: gen + 5, text: "salah".into() });
        assert!(h.app.stream.is_empty());
        h.app.on_event(AppEvent::GenDone { gen, result: Err("koneksi putus".into()) });
        assert!(!h.app.generating);
        assert_eq!(h.app.input.text(), "tolong bantu", "prompt dikembalikan agar bisa diulang");
        assert!(h.app.session.messages.is_empty());
        assert!(matches!(h.app.items.last(), Some(Item::Error(t)) if t.contains("koneksi putus")));
    }

    #[tokio::test]
    async fn failed_first_message_leaves_no_ghost_session_or_title() {
        let mut h = harness();
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.model = Some("m".into());
        h.app.send_prompt("pertanyaan pertama".into());
        assert_eq!(session::list().len(), 1, "tersimpan saat dikirim");
        assert_eq!(h.app.session.title, "pertanyaan pertama");
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::GenDone { gen, result: Err("429".into()) });
        assert!(session::list().is_empty(), "sesi hantu harus dihapus");
        assert_eq!(h.app.session.title, "Percakapan baru");
        assert_eq!(h.app.input.text(), "pertanyaan pertama");
    }

    #[tokio::test]
    async fn partial_answer_is_kept_on_abort() {
        let mut h = harness();
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.model = Some("m".into());
        h.app.send_prompt("tulis cerita".into());
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::Delta { gen, text: "Alkisah ".into() });
        h.app.on_event(AppEvent::Delta { gen, text: "di sebuah".into() });
        h.app.on_term(key(KeyCode::Esc));
        assert!(!h.app.generating);
        assert_eq!(h.app.session.messages.last().unwrap().content, "Alkisah di sebuah");
        h.app.on_event(AppEvent::GenDone { gen, result: Ok(Vec::new()) }); // event susulan diabaikan
        assert_eq!(h.app.session.messages.len(), 2);
    }

    #[tokio::test]
    async fn ctrl_c_quits() {
        let mut h = harness();
        h.app.on_term(Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
        assert!(h.app.quit);
    }

    // ---------- agen: tool + izin ----------

    #[tokio::test]
    async fn make_dir_asks_permission_then_creates_after_allow() {
        let mut h = harness();
        let work = h.work();
        h.model_asks("Baik, ", vec![call("make_dir", serde_json::json!({"path": "proyek/baru"}))]);

        assert!(matches!(&h.app.overlay, Some(Overlay::Permission(p)) if p.desc.title == "Membuat folder proyek/baru" && p.can_always));
        assert!(!work.join("proyek/baru").exists(), "belum boleh dibuat sebelum diizinkan");
        assert!(matches!(h.app.items.last(), Some(Item::Tool { status: ToolStatus::Pending, .. })));
        assert_eq!(h.app.session.messages.len(), 2);
        assert_eq!(h.app.session.messages[1].tool_calls.len(), 1);

        h.app.on_term(key(KeyCode::Char('y')));
        assert!(h.app.overlay.is_none());
        h.pump_tool().await;
        assert!(work.join("proyek/baru").is_dir(), "folder dibuat setelah izin");
        let last = h.app.session.messages.last().unwrap();
        assert_eq!((last.role, last.is_error), (Role::Tool, false));
        assert!(last.content.contains("dibuat"));
        assert!(h.app.generating, "setelah tool selesai, model dipanggil lagi untuk merangkum");
        assert!(session::load(&h.app.session.id).unwrap().messages.len() >= 3, "tersimpan");
    }

    #[tokio::test]
    async fn deny_and_esc_do_not_run_the_tool_but_tell_the_model() {
        for deny_key in [KeyCode::Char('n'), KeyCode::Esc] {
            let mut h = harness();
            let work = h.work();
            h.model_asks("", vec![call("make_dir", serde_json::json!({"path": "terlarang"}))]);
            h.app.on_term(key(deny_key));
            assert!(!work.join("terlarang").exists());
            let last = h.app.session.messages.last().unwrap();
            assert_eq!(last.content, DENIED_TEXT);
            assert!(last.is_error);
            assert!(h.app.items.iter().any(|i| matches!(i, Item::Tool { status: ToolStatus::Denied, .. })));
            assert!(h.app.generating, "model diberi tahu penolakan dan boleh menjawab");
        }
    }

    #[tokio::test]
    async fn always_grants_only_for_this_session_and_only_that_tool() {
        let mut h = harness();
        let work = h.work();
        h.model_asks("", vec![call("make_dir", serde_json::json!({"path": "a"}))]);
        h.app.on_term(key(KeyCode::Char('a')));
        h.pump_tool().await;
        assert!(work.join("a").is_dir());

        // putaran berikutnya: make_dir langsung jalan tanpa overlay
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::GenDone { gen, result: Ok(vec![call("make_dir", serde_json::json!({"path": "b"}))]) });
        assert!(h.app.overlay.is_none(), "sudah diizinkan selama sesi");
        h.pump_tool().await;
        assert!(work.join("b").is_dir());

        // tool lain tetap bertanya
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::GenDone { gen, result: Ok(vec![call("write_file", serde_json::json!({"path": "c.txt", "content": "x"}))]) });
        assert!(matches!(h.app.overlay, Some(Overlay::Permission(_))));
        assert!(!work.join("c.txt").exists());
    }

    #[tokio::test]
    async fn read_only_tools_run_without_asking() {
        let mut h = harness();
        let work = h.work();
        std::fs::write(work.join("catatan.txt"), "isi rahasia").unwrap();
        h.model_asks("", vec![call("list_dir", serde_json::json!({})), call("read_file", serde_json::json!({"path": "catatan.txt"}))]);
        assert!(h.app.overlay.is_none());
        h.pump_tool().await;
        h.pump_tool().await;
        let results: Vec<&ChatMessage> = h.app.session.messages.iter().filter(|m| m.role == Role::Tool).collect();
        assert_eq!(results.len(), 2);
        assert!(results[0].content.contains("catatan.txt"));
        assert_eq!(results[1].content, "isi rahasia");
    }

    #[tokio::test]
    async fn run_command_always_asks_and_cannot_be_granted_forever() {
        let mut h = harness();
        let work = h.work();
        h.model_asks("", vec![call("run_command", serde_json::json!({"command": "echo halo > keluar.txt"}))]);
        assert!(matches!(&h.app.overlay, Some(Overlay::Permission(p)) if !p.can_always && p.danger && p.desc.detail.as_deref() == Some("echo halo > keluar.txt")));
        h.app.on_term(key(KeyCode::Char('a')));
        assert!(matches!(h.app.overlay, Some(Overlay::Permission(_))), "tombol a tidak berlaku untuk perintah shell");
        assert!(!work.join("keluar.txt").exists());
        h.app.on_term(key(KeyCode::Char('y')));
        h.pump_tool().await;
        assert_eq!(std::fs::read_to_string(work.join("keluar.txt")).unwrap().trim(), "halo");
    }

    #[tokio::test]
    async fn config_can_deny_or_auto_allow_tools() {
        let mut h = harness();
        let work = h.work();
        h.app.cfg.permission.insert("make_dir".into(), "deny".into());
        h.model_asks("", vec![call("make_dir", serde_json::json!({"path": "x"}))]);
        assert!(h.app.overlay.is_none() && !work.join("x").exists());
        assert!(h.app.session.messages.iter().any(|m| m.role == Role::Tool && m.content.contains("pengaturan izin")));
        drop(h); // lepas kunci lingkungan sebelum membuat harness kedua

        let mut h = harness();
        let work = h.work();
        h.app.cfg.permission.insert("make_dir".into(), "allow".into());
        h.model_asks("", vec![call("make_dir", serde_json::json!({"path": "otomatis"}))]);
        assert!(h.app.overlay.is_none());
        h.pump_tool().await;
        assert!(work.join("otomatis").is_dir());
    }

    #[tokio::test]
    async fn path_escape_is_refused_even_after_permission() {
        let mut h = harness();
        let work = h.work();
        h.model_asks("", vec![call("write_file", serde_json::json!({"path": "../bocor.txt", "content": "x"}))]);
        h.app.on_term(key(KeyCode::Char('y')));
        h.pump_tool().await;
        assert!(!work.parent().unwrap().join("bocor.txt").exists());
        let last = h.app.session.messages.iter().rev().find(|m| m.role == Role::Tool).unwrap();
        assert!(last.is_error && last.content.contains("luar"), "{}", last.content);
        assert!(h.app.items.iter().any(|i| matches!(i, Item::Tool { status: ToolStatus::Error, .. })));
    }

    #[tokio::test]
    async fn unknown_tool_is_reported_not_crashed() {
        let mut h = harness();
        h.model_asks("", vec![call("hapus_semua", serde_json::json!({}))]);
        assert!(h.app.overlay.is_none());
        let last = h.app.session.messages.iter().rev().find(|m| m.role == Role::Tool).unwrap();
        assert!(last.is_error && last.content.contains("tidak dikenal"));
    }

    #[tokio::test]
    async fn ctrl_c_during_permission_cancels_and_keeps_history_valid() {
        let mut h = harness();
        h.work();
        h.model_asks("", vec![call("make_dir", serde_json::json!({"path": "a"})), call("make_dir", serde_json::json!({"path": "b"}))]);
        assert!(matches!(h.app.overlay, Some(Overlay::Permission(_))));
        h.app.on_term(Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)));
        assert!(h.app.quit && h.app.overlay.is_none());
        let msgs = &h.app.session.messages;
        let calls = msgs.iter().flat_map(|m| m.tool_calls.iter()).count();
        let results = msgs.iter().filter(|m| m.role == Role::Tool).count();
        assert_eq!(calls, results, "setiap permintaan tool harus punya hasil agar sesi valid saat dilanjutkan");
        assert!(msgs.iter().filter(|m| m.role == Role::Tool).all(|m| m.content == CANCELLED_TEXT));
        assert!(h.app.exit_summary().is_some());
    }

    #[tokio::test]
    async fn runaway_tool_loops_stop_at_the_round_limit() {
        let mut h = harness();
        h.work();
        h.model_asks("", vec![call("list_dir", serde_json::json!({}))]);
        h.app.rounds = tools::MAX_ROUNDS; // seolah sudah banyak putaran
        h.pump_tool().await;
        assert!(!h.app.generating, "tidak memanggil model lagi");
        assert!(matches!(h.app.items.last(), Some(Item::Notice(t)) if t.contains("batas")));
    }

    #[tokio::test]
    async fn tool_history_survives_save_and_reload() {
        let mut h = harness();
        let c1 = call("make_dir", serde_json::json!({"path": "ok"}));
        let c2 = call("make_dir", serde_json::json!({"path": "no"}));
        let c3 = call("read_file", serde_json::json!({"path": "x"}));
        h.app.session.messages = vec![
            ChatMessage::user("buat"),
            ChatMessage::assistant_with_calls("Siap", vec![c1.clone(), c2.clone(), c3.clone()]),
            ChatMessage::tool_result(&c1, "Folder ok dibuat.", false),
            ChatMessage::tool_result(&c2, DENIED_TEXT, true),
            ChatMessage::tool_result(&c3, "gagal", true),
            ChatMessage::assistant("Selesai."),
        ];
        h.app.save_session();
        let loaded = session::load(&h.app.session.id).unwrap();
        assert_eq!(loaded.messages[1].tool_calls.len(), 3);
        h.app.session = loaded;
        h.app.rebuild_items();
        let st: Vec<ToolStatus> = h.app.items.iter().filter_map(|i| if let Item::Tool { status, .. } = i { Some(*status) } else { None }).collect();
        assert_eq!(st, vec![ToolStatus::Ok, ToolStatus::Denied, ToolStatus::Error]);
        assert!(matches!(h.app.items.last(), Some(Item::Assistant(t)) if t == "Selesai."));
    }

    #[tokio::test]
    async fn tools_toggle_and_permissions_picker_persist() {
        let mut h = harness();
        assert!(h.app.tools_enabled());
        h.app.run_command("tools", "");
        assert!(!h.app.tools_enabled());
        assert_eq!(config::load_config().tools, Some(false));

        h.app.run_command("permissions", "");
        h.app.on_term(key(KeyCode::Down));
        h.app.on_term(key(KeyCode::Down)); // make_dir
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(config::load_config().permission.get("make_dir").map(String::as_str), Some("deny"));
        assert!(matches!(&h.app.overlay, Some(Overlay::Picker(p)) if p.kind == PickerKind::Permissions && p.sel == 2), "picker tetap terbuka di baris yang sama");
    }

    // ---------- command riwayat ----------

    fn convo(h: &mut Harness) {
        h.app.session.messages = vec![ChatMessage::user("satu"), ChatMessage::assistant("A1"), ChatMessage::user("dua"), ChatMessage::assistant("A2")];
        h.app.session.auto_title();
        h.app.save_session();
        h.app.rebuild_items();
    }

    #[tokio::test]
    async fn undo_and_redo_restore_the_last_exchange() {
        let mut h = harness();
        convo(&mut h);
        h.app.run_command("undo", "");
        assert_eq!(h.app.session.messages.len(), 2);
        assert_eq!(h.app.items.len(), 2);
        h.app.run_command("undo", "");
        assert!(h.app.session.messages.is_empty());
        assert!(session::list().is_empty(), "sesi kosong tidak meninggalkan berkas");
        h.app.run_command("redo", "");
        h.app.run_command("redo", "");
        assert_eq!(h.app.session.messages.len(), 4);
        assert_eq!(session::load(&h.app.session.id).unwrap().messages.len(), 4);
        h.app.run_command("redo", "");
        assert!(matches!(h.app.items.last(), Some(Item::Notice(_))));
    }

    #[tokio::test]
    async fn retry_drops_the_answer_and_asks_again() {
        let mut h = harness();
        convo(&mut h);
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.model = Some("m".into());
        h.app.run_command("retry", "");
        assert!(h.app.generating);
        assert_eq!(h.app.session.messages.len(), 3, "jawaban terakhir dibuang, pertanyaan tetap");
        assert_eq!(h.app.session.messages.last().unwrap().content, "dua");
    }

    #[tokio::test]
    async fn compact_replaces_history_with_the_summary() {
        let mut h = harness();
        convo(&mut h);
        h.app.provider = config::find_provider(&h.app.cfg, "ollama");
        h.app.model = Some("m".into());
        h.app.run_command("compact", "");
        assert!(h.app.generating && h.app.gen_kind == GenKind::Compact);
        h.app.gen_id += 1;
        let gen = h.app.gen_id;
        h.app.on_event(AppEvent::Delta { gen, text: "Ringkas: dua pertanyaan.".into() });
        h.app.on_event(AppEvent::GenDone { gen, result: Ok(vec![]) });
        assert_eq!(h.app.session.messages.len(), 2);
        assert_eq!(h.app.session.messages[1].content, "Ringkas: dua pertanyaan.");
        assert!(!h.app.generating);
        assert_eq!(session::load(&h.app.session.id).unwrap().messages.len(), 2);
    }

    #[tokio::test]
    async fn export_writes_markdown_into_the_working_folder() {
        let mut h = harness();
        let work = h.work();
        convo(&mut h);
        h.app.run_command("export", "");
        let f: Vec<_> = std::fs::read_dir(&work).unwrap().flatten().collect();
        assert_eq!(f.len(), 1);
        let text = std::fs::read_to_string(f[0].path()).unwrap();
        assert!(text.contains("## Pengguna") && text.contains("A2"));
        h.app.run_command("export", "");
        assert_eq!(std::fs::read_dir(&work).unwrap().count(), 2, "tidak menimpa ekspor sebelumnya");
    }

    #[tokio::test]
    async fn aliases_info_pwd_details_theme_and_disconnect() {
        let mut h = harness();
        convo(&mut h);
        type_text(&mut h.app, "/resume");
        h.app.on_term(key(KeyCode::Enter));
        assert!(matches!(&h.app.overlay, Some(Overlay::Picker(p)) if p.kind == PickerKind::Sessions));
        h.app.on_term(key(KeyCode::Esc));

        h.app.run_command("info", "");
        assert!(matches!(h.app.items.last(), Some(Item::Notice(t)) if t.contains("zvx -s") && t.contains(&h.app.session.id) && t.contains("make_dir=tanya dulu")));
        h.app.run_command("pwd", "");
        assert!(matches!(h.app.items.last(), Some(Item::Notice(t)) if t.contains("Folder kerja")));
        h.app.run_command("details", "");
        assert!(h.app.show_details);

        h.app.run_command("theme", "");
        type_text(&mut h.app, "oranye");
        h.app.on_term(key(KeyCode::Enter));
        assert_eq!(h.app.th.name, "oranye");
        assert_eq!(config::load_config().theme.as_deref(), Some("oranye"));

        config::set_key("openai", "sk-hapus-saya-123456").unwrap();
        h.app.reload_config();
        h.app.run_command("disconnect", "");
        h.app.on_term(key(KeyCode::Enter));
        assert!(config::load_auth().keys.is_empty());

        type_text(&mut h.app, "/quit");
        h.app.on_term(key(KeyCode::Enter));
        assert!(h.app.quit);
    }

    #[tokio::test]
    async fn exit_summary_only_when_there_is_a_conversation() {
        let mut h = harness();
        assert!(h.app.exit_summary().is_none());
        convo(&mut h);
        let (title, id) = h.app.exit_summary().unwrap();
        assert_eq!(title, "satu");
        assert_eq!(id, h.app.session.id);
    }
}
