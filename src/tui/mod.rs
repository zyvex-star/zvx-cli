pub mod app;
pub mod banner;
pub mod input;
pub mod markdown;
pub mod theme;
pub mod ui;

use anyhow::Result;
use app::{App, AppEvent, RunOptions};
use crossterm::event::{DisableBracketedPaste, EnableBracketedPaste, EventStream};
use crossterm::execute;
use crossterm::terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen};
use futures_util::StreamExt;
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::stdout;
use std::time::Duration;

fn restore() {
    let _ = disable_raw_mode();
    let _ = execute!(stdout(), DisableBracketedPaste, LeaveAlternateScreen);
}

/// Menjalankan layar interaktif; mengembalikan (judul, id) sesi bila ada percakapan tersimpan.
pub async fn run(opts: RunOptions) -> Result<Option<(String, String)>> {
    enable_raw_mode()?;
    execute!(stdout(), EnterAlternateScreen, EnableBracketedPaste)?;
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore();
        original(info);
    }));

    let result = event_loop(opts).await;
    restore();
    result
}

async fn event_loop(opts: RunOptions) -> Result<Option<(String, String)>> {
    let mut term = Terminal::new(CrosstermBackend::new(stdout()))?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AppEvent>();
    let mut app = App::new(opts, tx);
    let mut events = EventStream::new();
    let mut ticker = tokio::time::interval(Duration::from_millis(120));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        term.draw(|f| ui::draw(f, &mut app))?;
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(e)) => app.on_term(e),
                Some(Err(_)) => {}
                None => break,
            },
            Some(ae) = rx.recv() => app.on_event(ae),
            _ = ticker.tick() => app.on_tick(),
        }
        if app.quit {
            break;
        }
    }
    app.abort_generation();
    Ok(app.exit_summary())
}
