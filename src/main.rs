use anyhow::{anyhow, bail, Result};
use clap::{Parser, Subcommand};
use std::io::{IsTerminal, Read, Write};
use zvx::chat::ChatMessage;
use zvx::config;
use zvx::provider::{self, Request};
use zvx::session::{self, Session};
use zvx::tui::app::RunOptions;
use zvx::util::{now_secs, rel_time};
use zvx::{commands, paths};

#[derive(Parser)]
#[command(
    name = "zvx",
    version,
    about = "ZVX AI CLI — terminal AI untuk semua provider",
    long_about = "ZVX AI CLI — terminal AI untuk semua provider.\n\nTanpa subcommand, `zvx` membuka layar interaktif (ketik / untuk daftar perintah)."
)]
struct Cli {
    /// Lanjutkan percakapan terakhir
    #[arg(short = 'c', long = "continue", global = true)]
    continue_last: bool,
    /// Buka sesi tertentu (ID atau awalan ID)
    #[arg(short = 's', long, global = true)]
    session: Option<String>,
    /// Model dalam format provider/model, mis. openai/gpt-4o
    #[arg(short = 'm', long, global = true)]
    model: Option<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Tanya sekali jalan; juga membaca dari pipe: cat log | zvx ask "jelaskan"
    Ask {
        /// Teks pertanyaan
        prompt: Vec<String>,
        /// Prompt sistem untuk permintaan ini
        #[arg(long)]
        system: Option<String>,
        /// Jangan simpan ke riwayat
        #[arg(long)]
        no_save: bool,
    },
    /// Tampilkan daftar model dari provider (diambil langsung)
    Models {
        /// ID provider (bawaan: provider aktif)
        #[arg(short, long)]
        provider: Option<String>,
    },
    /// Daftar provider dan statusnya
    Providers,
    /// Riwayat percakapan
    Sessions {
        #[command(subcommand)]
        action: Option<SessionsCmd>,
    },
    /// Kelola kunci API
    Auth {
        #[command(subcommand)]
        action: AuthCmd,
    },
    /// Command kustom Python untuk palet "/"
    Commands {
        #[command(subcommand)]
        action: CommandsCmd,
    },
    /// Tampilkan lokasi file konfigurasi dan data
    Paths,
}

#[derive(Subcommand)]
enum SessionsCmd {
    /// Daftar sesi (bawaan)
    List,
    /// Cetak isi sesi
    Show { id: String },
    /// Hapus sesi
    Rm { id: String },
}

#[derive(Subcommand)]
enum AuthCmd {
    /// Simpan kunci: zvx auth set openai (kunci dibaca dari stdin, tidak ditampilkan)
    Set {
        provider: String,
        /// Kunci langsung (hati-hati: tercatat di riwayat shell)
        #[arg(long)]
        key: Option<String>,
    },
    /// Hapus kunci tersimpan
    Rm { provider: String },
    /// Tampilkan sumber kunci tiap provider (tanpa nilainya)
    List,
}

#[derive(Subcommand)]
enum CommandsCmd {
    /// Tulis contoh command kustom ke ~/.config/zvx/commands/
    Init,
    /// Daftar command kustom yang ditemukan
    List,
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("zvx: {e}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    match cli.cmd {
        None => {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                bail!("layar interaktif butuh terminal. Untuk skrip/pipe pakai: zvx ask \"pertanyaan\"");
            }
            let summary = zvx::tui::run(RunOptions { continue_last: cli.continue_last, session: cli.session, model: cli.model }).await?;
            print_exit_summary(summary);
            Ok(())
        }
        Some(Cmd::Ask { prompt, system, no_save }) => ask(prompt, system, no_save, cli.model, cli.session, cli.continue_last).await,
        Some(Cmd::Models { provider }) => models(provider, cli.model).await,
        Some(Cmd::Providers) => providers(),
        Some(Cmd::Sessions { action }) => sessions(action),
        Some(Cmd::Auth { action }) => auth(action),
        Some(Cmd::Commands { action }) => commands_cmd(action),
        Some(Cmd::Paths) => {
            println!("config   : {}", paths::config_file().display());
            println!("kunci    : {}", paths::auth_file().display());
            println!("command  : {}", paths::commands_dir().display());
            println!("riwayat  : {}", paths::sessions_dir().display());
            Ok(())
        }
    }
}

/// Seperti opencode: setelah keluar, tampilkan sesi dan cara melanjutkannya.
fn print_exit_summary(summary: Option<(String, String)>) {
    let Some((title, id)) = summary else { return };
    let color = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let dim = |s: &str| if color { format!("\x1b[2m{s}\x1b[0m") } else { s.to_string() };
    let bold = |s: &str| if color { format!("\x1b[1m{s}\x1b[0m") } else { s.to_string() };
    println!();
    println!("  {}  {}", dim("Sesi     "), bold(&title));
    println!("  {}  zvx -s {}", dim("Lanjutkan"), id);
    println!("  {}  zvx -c", dim("Terakhir "));
    println!();
}

fn resolve_target(model_flag: Option<&str>, cfg: &config::Config) -> Result<(zvx::presets::ProviderDef, String)> {
    if let Some(r) = model_flag {
        let (p, m) = config::split_model_ref(r).ok_or_else(|| anyhow!("format --model harus provider/model, mis. openai/gpt-4o"))?;
        let def = config::find_provider(cfg, &p).ok_or_else(|| anyhow!("provider \"{p}\" tidak dikenal (lihat: zvx providers)"))?;
        return Ok((def, m));
    }
    let p = cfg.default_provider.clone().ok_or_else(|| anyhow!("belum ada provider aktif. Jalankan `zvx` lalu /connect, atau pakai --model provider/model"))?;
    let m = cfg.default_model.clone().ok_or_else(|| anyhow!("belum memilih model. Jalankan `zvx` lalu /models, atau pakai --model provider/model"))?;
    let def = config::find_provider(cfg, &p).ok_or_else(|| anyhow!("provider \"{p}\" tidak ditemukan di konfigurasi"))?;
    Ok((def, m))
}

async fn ask(prompt: Vec<String>, system: Option<String>, no_save: bool, model: Option<String>, session_id: Option<String>, continue_last: bool) -> Result<()> {
    let mut text = prompt.join(" ");
    if !std::io::stdin().is_terminal() {
        let mut piped = String::new();
        std::io::stdin().read_to_string(&mut piped)?;
        let piped = piped.trim_end().to_string();
        if !piped.is_empty() {
            text = if text.trim().is_empty() { piped } else { format!("{}\n\n{}", text.trim(), piped) };
        }
    }
    if text.trim().is_empty() {
        bail!("tidak ada pertanyaan. Pemakaian: zvx ask \"pertanyaan\"  atau  cat berkas | zvx ask \"jelaskan\"");
    }

    let cfg = config::load_config();
    let auth = config::load_auth();
    let (def, model) = resolve_target(model.as_deref(), &cfg)?;
    let key = config::resolve_key(&def, &auth);
    if def.needs_key && key.is_none() {
        bail!("belum ada kunci API untuk {}. Jalankan `zvx auth set {}` atau set variabel lingkungan.", def.name, def.id);
    }

    let mut sess = if let Some(id) = session_id {
        session::load(&session::resolve(&id)?)?
    } else if continue_last {
        match session::list().first() {
            Some(m) => session::load(&m.id)?,
            None => Session::new(),
        }
    } else {
        Session::new()
    };
    let before = sess.messages.len();
    sess.messages.push(ChatMessage::user(text.trim().to_string()));

    let req = Request {
        def: def.clone(),
        key,
        model: model.clone(),
        system: system.or(cfg.system.clone()),
        messages: sess.messages.clone(),
        max_tokens: cfg.max_tokens.unwrap_or(4096),
        tools: Vec::new(), // `zvx ask` non-interaktif: tanpa tool (tidak ada tempat meminta izin)
    };
    let client = provider::http_client();
    let mut answer = String::new();
    let mut out = std::io::stdout();
    let result = provider::stream_chat(&client, &req, |t| {
        answer.push_str(&t);
        let _ = out.write_all(t.as_bytes());
        let _ = out.flush();
    })
    .await;
    if !answer.is_empty() && !answer.ends_with('\n') {
        println!();
    }
    if let Err(e) = result {
        if answer.is_empty() {
            return Err(anyhow!("{e}"));
        }
        eprintln!("zvx: jawaban terputus: {e}");
    }
    if !no_save && !answer.trim().is_empty() {
        sess.messages.push(ChatMessage::assistant(answer));
        sess.provider = Some(def.id);
        sess.model = Some(model);
        if sess.messages.len() > before {
            sess.auto_title();
        }
        session::save(&mut sess)?;
    }
    Ok(())
}

async fn models(provider_id: Option<String>, model_flag: Option<String>) -> Result<()> {
    let cfg = config::load_config();
    let auth = config::load_auth();
    let id = provider_id
        .or_else(|| model_flag.as_deref().and_then(|m| config::split_model_ref(m).map(|x| x.0)))
        .or(cfg.default_provider.clone())
        .ok_or_else(|| anyhow!("pilih provider: zvx models --provider openai"))?;
    let def = config::find_provider(&cfg, &id).ok_or_else(|| anyhow!("provider \"{id}\" tidak dikenal"))?;
    let key = config::resolve_key(&def, &auth);
    let list = provider::list_models(&provider::http_client(), &def, key.as_deref()).await.map_err(|e| anyhow!("{e}"))?;
    if list.is_empty() {
        eprintln!("(provider tidak mengembalikan model)");
    }
    for m in list {
        println!("{m}");
    }
    Ok(())
}

fn providers() -> Result<()> {
    let cfg = config::load_config();
    let auth = config::load_auth();
    println!("{:<12} {:<20} {:<10} STATUS", "ID", "NAMA", "JENIS");
    for d in config::all_providers(&cfg) {
        let kind = format!("{:?}", d.kind).to_lowercase();
        let status = if config::is_connected(&d, &auth) { format!("terhubung ({})", config::key_source(&d, &auth)) } else { "belum ada kunci".to_string() };
        let active = if cfg.default_provider.as_deref() == Some(d.id.as_str()) { " *" } else { "" };
        println!("{:<12} {:<20} {:<10} {}{}", d.id, d.name, kind, status, active);
    }
    Ok(())
}

fn sessions(action: Option<SessionsCmd>) -> Result<()> {
    match action.unwrap_or(SessionsCmd::List) {
        SessionsCmd::List => {
            let list = session::list();
            if list.is_empty() {
                println!("Belum ada riwayat.");
            }
            let now = now_secs();
            for m in list {
                println!("{:<22} {:<14} {}", m.id, rel_time(m.updated_at, now), m.title);
            }
        }
        SessionsCmd::Show { id } => {
            let s = session::load(&session::resolve(&id)?)?;
            println!("# {}\n", s.title);
            for m in s.messages {
                let who = match m.role {
                    zvx::chat::Role::User => "Kamu",
                    zvx::chat::Role::Assistant => "ZVX",
                    zvx::chat::Role::Tool => "Tool",
                };
                println!("[{who}]\n{}\n", m.content);
            }
        }
        SessionsCmd::Rm { id } => {
            let full = session::resolve(&id)?;
            session::delete(&full)?;
            println!("Sesi {full} dihapus.");
        }
    }
    Ok(())
}

fn read_secret(prompt: &str) -> Result<String> {
    let tty = std::io::stdin().is_terminal();
    if tty {
        eprint!("{prompt}");
        let _ = std::io::stderr().flush();
        #[cfg(unix)]
        let _ = std::process::Command::new("stty").arg("-echo").status();
    }
    let mut line = String::new();
    let r = std::io::stdin().read_line(&mut line);
    if tty {
        #[cfg(unix)]
        let _ = std::process::Command::new("stty").arg("echo").status();
        eprintln!();
    }
    r?;
    Ok(line.trim().to_string())
}

fn auth(action: AuthCmd) -> Result<()> {
    let cfg = config::load_config();
    match action {
        AuthCmd::Set { provider, key } => {
            let def = config::find_provider(&cfg, &provider).ok_or_else(|| anyhow!("provider \"{provider}\" tidak dikenal (lihat: zvx providers)"))?;
            let key = match key {
                Some(k) => k,
                None => read_secret(&format!("Kunci API {} (tidak ditampilkan): ", def.name))?,
            };
            if key.is_empty() {
                bail!("kunci kosong, dibatalkan");
            }
            config::set_key(&def.id, &key)?;
            println!("Kunci {} tersimpan di {} (izin 600).", def.name, paths::auth_file().display());
        }
        AuthCmd::Rm { provider } => {
            if config::remove_key(&provider)? {
                println!("Kunci {provider} dihapus.");
            } else {
                println!("Tidak ada kunci tersimpan untuk {provider}.");
            }
        }
        AuthCmd::List => {
            let auth = config::load_auth();
            for d in config::all_providers(&cfg) {
                println!("{:<12} {}", d.id, config::key_source(&d, &auth));
            }
        }
    }
    Ok(())
}

fn commands_cmd(action: CommandsCmd) -> Result<()> {
    let dir = paths::commands_dir();
    match action {
        CommandsCmd::Init => {
            let written = commands::init_examples(&dir)?;
            if written.is_empty() {
                println!("Contoh sudah ada di {}", dir.display());
            } else {
                println!("Ditulis ke {}: {}", dir.display(), written.join(", "));
                println!("Buka `zvx` dan ketik / untuk melihatnya di palet.");
            }
        }
        CommandsCmd::List => {
            let found = commands::discover_custom(&dir);
            if found.is_empty() {
                println!("Belum ada command kustom di {} (coba: zvx commands init)", dir.display());
            }
            for c in found {
                println!("/{:<14} {}", c.name, c.desc);
            }
        }
    }
    Ok(())
}
