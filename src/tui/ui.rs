//! Menggambar layar: Beranda (ASCII art), Percakapan, palet "/", dan overlay.

use super::app::{App, Item, Overlay, PermState, Picker, PromptState, ToolStatus};
use super::banner;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// Potong sesuai lebar tampilan, tambah "…" bila terpotong.
pub fn fit(s: &str, w: usize) -> String {
    if s.width() <= w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut cur = 0;
    for c in s.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if cur + cw + 1 > w {
            break;
        }
        out.push(c);
        cur += cw;
    }
    out.push('…');
    out
}

fn pad_to(s: &str, w: usize) -> String {
    let cur = s.width();
    if cur >= w {
        s.to_string()
    } else {
        format!("{s}{}", " ".repeat(w - cur))
    }
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect::new(area.x + (area.width - w) / 2, area.y + (area.height - h) / 2, w, h)
}

/// Bungkus teks polos per kata sesuai lebar tampilan (kata yang lebih panjang dari baris dipotong paksa).
fn plain_rows(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    for line in text.split('\n') {
        let mut cur = String::new();
        let mut cur_w = 0usize;
        for word in line.split(' ') {
            let ww = word.width();
            let sep = if cur.is_empty() { 0 } else { 1 };
            if !cur.is_empty() && cur_w + sep + ww > width {
                rows.push(std::mem::take(&mut cur));
                cur_w = 0;
            }
            if ww > width {
                // kata terlalu panjang: potong per karakter
                for c in word.chars() {
                    let cw = UnicodeWidthChar::width(c).unwrap_or(0);
                    if cur_w + cw > width && !cur.is_empty() {
                        rows.push(std::mem::take(&mut cur));
                        cur_w = 0;
                    }
                    cur.push(c);
                    cur_w += cw;
                }
            } else {
                if !cur.is_empty() {
                    cur.push(' ');
                    cur_w += 1;
                }
                cur.push_str(word);
                cur_w += ww;
            }
        }
        rows.push(cur);
    }
    rows
}

pub fn draw(f: &mut Frame, app: &mut App) {
    let area = f.area();
    if area.width < 10 || area.height < 4 {
        f.render_widget(Paragraph::new("ZVX: terminal kecil").wrap(ratatui::widgets::Wrap { trim: true }), area);
        return;
    }
    let mut cursor: Option<(u16, u16)> = None;
    let input_rect = if app.items.is_empty() && !app.generating {
        draw_home(f, app, area, &mut cursor)
    } else {
        draw_chat(f, app, area, &mut cursor)
    };
    draw_palette(f, app, area, input_rect);
    draw_overlay(f, app, area, &mut cursor);
    if let Some((x, y)) = cursor {
        f.set_cursor_position((x, y));
    }
}

// ---------- kotak input ----------

fn input_height(app: &mut App, outer_w: u16) -> u16 {
    let inner = (outer_w as usize).saturating_sub(4).max(1);
    app.input_w = inner;
    (app.input.rows(inner).len() as u16 + 2).clamp(3, 8)
}

fn draw_input(f: &mut Frame, app: &App, rect: Rect, cursor: &mut Option<(u16, u16)>) {
    let th = app.th;
    let focused = app.overlay.is_none();
    let border = if focused { Style::default().fg(th.accent()) } else { th.dim() };
    let block = Block::bordered().border_type(BorderType::Rounded).border_style(border);
    let inner = block.inner(rect);
    f.render_widget(block, rect);

    let text_w = (inner.width as usize).saturating_sub(2).max(1);
    let rows = app.input.rows(text_w);
    let (crow, ccol) = app.input.cursor_pos(text_w);
    let vis = inner.height as usize;
    let off = if crow >= vis { crow + 1 - vis } else { 0 };

    let mut lines: Vec<Line> = Vec::new();
    if app.input.is_empty() {
        lines.push(Line::from(vec![
            Span::styled("› ", Style::default().fg(th.accent())),
            Span::styled(fit("Tanyakan apa saja…  (/ untuk perintah)", text_w), th.dim()),
        ]));
    } else {
        for (i, r) in rows.iter().enumerate().skip(off).take(vis) {
            let prefix = if i == 0 { Span::styled("› ", Style::default().fg(th.accent())) } else { Span::raw("  ") };
            lines.push(Line::from(vec![prefix, Span::raw(app.input.row_text(r))]));
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
    if focused {
        *cursor = Some((inner.x + 2 + ccol.min(text_w) as u16, inner.y + (crow - off) as u16));
    }
}

// ---------- beranda ----------

fn draw_home(f: &mut Frame, app: &mut App, area: Rect, cursor: &mut Option<(u16, u16)>) -> Rect {
    let th = app.th;
    let w = area.width.min(72);
    let x = area.x + (area.width - w) / 2;
    let mode = banner::mode_for(area.width, area.height);
    let art = banner::lines(mode);
    let in_h = input_height(app, w);

    // tinggi total: banner + jarak + tagline + jarak + input + status + hint
    let total = art.len() as u16 + 1 + 1 + 1 + in_h + 1 + 1 + 1;
    let top = area.y + area.height.saturating_sub(total) / 2;

    let n = art.len().max(2) as f32 - 1.0;
    let art_lines: Vec<Line> = art
        .iter()
        .enumerate()
        .map(|(i, l)| Line::from(Span::styled(l.clone(), Style::default().fg(th.gradient(i as f32 / n)).add_modifier(Modifier::BOLD))))
        .collect();
    let mut y = top;
    f.render_widget(Paragraph::new(art_lines.clone()).alignment(Alignment::Center), Rect::new(area.x, y, area.width, art_lines.len() as u16));
    y += art_lines.len() as u16 + 1;

    f.render_widget(
        Paragraph::new(Line::from(Span::styled("Terminal AI untuk semua provider", th.dim()))).alignment(Alignment::Center),
        Rect::new(area.x, y, area.width, 1),
    );
    y += 2;

    let input_rect = Rect::new(x, y.min(area.y + area.height.saturating_sub(in_h)), w, in_h);
    draw_input(f, app, input_rect, cursor);
    y = input_rect.y + in_h;

    let status = if app.ready() {
        Line::from(vec![
            Span::styled("● ", Style::default().fg(th.ok())),
            Span::raw(format!("{}/{}", app.provider.as_ref().map(|d| d.id.as_str()).unwrap_or("?"), app.model.as_deref().unwrap_or("?"))),
        ])
    } else if app.provider.is_some() {
        Line::from(vec![Span::styled("○ ", th.dim()), Span::raw("Pilih model dengan "), Span::styled("/models", th.accent_style())])
    } else {
        Line::from(vec![Span::styled("○ ", th.dim()), Span::raw("Belum ada provider · ketik "), Span::styled("/connect", th.accent_style()), Span::raw(" untuk mulai")])
    };
    if y < area.y + area.height {
        f.render_widget(Paragraph::new(status).alignment(Alignment::Center), Rect::new(area.x, y, area.width, 1));
    }
    y += 1;
    if y < area.y + area.height {
        let full = if area.width >= 56 { "/ perintah · Alt+Enter baris baru · Ctrl+C keluar" } else { "/ perintah · Ctrl+C keluar" };
        let hint = if let Some((t, _)) = &app.toast { Span::styled(fit(t, area.width as usize), th.accent_style().add_modifier(Modifier::BOLD)) } else { Span::styled(fit(full, area.width as usize), th.dim()) };
        f.render_widget(Paragraph::new(Line::from(hint)).alignment(Alignment::Center), Rect::new(area.x, y, area.width, 1));
    }
    input_rect
}

// ---------- percakapan ----------

fn build_lines(app: &mut App, width: usize) -> Vec<Line<'static>> {
    let th = app.th;
    let mut out: Vec<Line<'static>> = Vec::new();
    for idx in 0..app.items.len() {
        match app.items[idx].clone() {
            Item::User(t) => {
                for row in plain_rows(&t, width.saturating_sub(2)) {
                    out.push(Line::from(vec![Span::styled("▌ ", Style::default().fg(th.accent())), Span::styled(row, th.bold())]));
                }
            }
            Item::Assistant(_) => {
                for l in app.item_lines(idx, width) {
                    let mut spans = vec![Span::raw("  ")];
                    spans.extend(l.spans);
                    out.push(Line::from(spans));
                }
            }
            Item::Notice(t) => {
                for (i, row) in plain_rows(&t, width.saturating_sub(2)).into_iter().enumerate() {
                    out.push(Line::from(vec![Span::styled(if i == 0 { "· " } else { "  " }, th.dim()), Span::styled(row, th.dim().add_modifier(Modifier::ITALIC))]));
                }
            }
            Item::Tool { title, status, output, .. } => {
                let (glyph, gstyle, label) = match status {
                    ToolStatus::Pending => ("…".to_string(), th.dim(), ""),
                    ToolStatus::Running => (SPINNER[app.tick % SPINNER.len()].to_string(), th.accent_style(), ""),
                    ToolStatus::Ok => ("✓".to_string(), Style::default().fg(th.ok()), ""),
                    ToolStatus::Error => ("✖".to_string(), Style::default().fg(th.danger()), " galat"),
                    ToolStatus::Denied => ("⊘".to_string(), th.dim(), " ditolak"),
                };
                let rows = plain_rows(&title, width.saturating_sub(6));
                let last = rows.len().saturating_sub(1);
                for (i, row) in rows.into_iter().enumerate() {
                    let mut spans = vec![Span::styled(if i == 0 { "⚙ " } else { "  " }, Style::default().fg(th.accent2())), Span::raw(row)];
                    if i == last {
                        spans.push(Span::raw("  "));
                        spans.push(Span::styled(format!("{glyph}{label}"), gstyle));
                    }
                    out.push(Line::from(spans));
                }
                let show_out = !output.is_empty() && (app.show_details || status == ToolStatus::Error);
                if show_out {
                    let all: Vec<String> = output.lines().flat_map(|l| plain_rows(l, width.saturating_sub(6))).collect();
                    for row in all.iter().take(10) {
                        out.push(Line::from(vec![Span::styled("  │ ", th.dim()), Span::styled(row.clone(), th.dim())]));
                    }
                    if all.len() > 10 {
                        out.push(Line::from(Span::styled(format!("  │ … {} baris lagi (/details)", all.len() - 10), th.dim())));
                    }
                }
            }
            Item::Error(t) => {
                for (i, row) in plain_rows(&format!("Galat: {t}"), width.saturating_sub(2)).into_iter().enumerate() {
                    out.push(Line::from(vec![Span::styled(if i == 0 { "✖ " } else { "  " }, Style::default().fg(th.danger())), Span::styled(row, Style::default().fg(th.danger()))]));
                }
            }
        }
        let next_is_tool = matches!(app.items.get(idx + 1), Some(Item::Tool { .. }));
        let this_is_tool = matches!(app.items[idx], Item::Tool { .. });
        if !(this_is_tool && next_is_tool) {
            out.push(Line::default());
        }
    }
    if app.generating {
        if app.stream.is_empty() {
            let sp = SPINNER[app.tick % SPINNER.len()];
            out.push(Line::from(vec![Span::raw("  "), Span::styled(format!("{sp} Menunggu jawaban…"), th.dim())]));
        } else {
            let mut lines = super::markdown::render(&app.stream, width.saturating_sub(2), &th);
            if let Some(last) = lines.last_mut() {
                last.spans.push(Span::styled("▍", Style::default().fg(th.accent())));
            }
            for l in lines {
                let mut spans = vec![Span::raw("  ")];
                spans.extend(l.spans);
                out.push(Line::from(spans));
            }
        }
    } else if out.last().map(|l| l.spans.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

fn draw_chat(f: &mut Frame, app: &mut App, area: Rect, cursor: &mut Option<(u16, u16)>) -> Rect {
    let th = app.th;
    let in_h = input_height(app, area.width);
    let [header, body, input, footer] = Layout::vertical([Constraint::Length(1), Constraint::Min(1), Constraint::Length(in_h), Constraint::Length(1)]).areas(area);

    // header
    let model = match (&app.provider, &app.model) {
        (Some(d), Some(m)) => format!("{}/{}", d.id, m),
        (Some(d), None) => format!("{} (pilih model)", d.id),
        _ => "belum ada provider".to_string(),
    };
    let left = vec![Span::styled(" ZVX AI ", th.selected()), Span::styled(format!("  {}", fit(&app.session.title, (area.width as usize).saturating_sub(model.width() + 14))), th.dim())];
    let used: usize = 8 + 2 + fit(&app.session.title, (area.width as usize).saturating_sub(model.width() + 14)).width();
    let right_w = (area.width as usize).saturating_sub(used + 1);
    let mut spans = left;
    spans.push(Span::raw(" ".repeat(right_w.saturating_sub(model.width().min(right_w)))));
    spans.push(Span::styled(fit(&model, right_w), th.dim()));
    f.render_widget(Paragraph::new(Line::from(spans)), header);

    // pesan
    let width = body.width as usize;
    let lines = build_lines(app, width);
    app.view_h = body.height as usize;
    let h = body.height as usize;
    let total = lines.len();
    let max_back = total.saturating_sub(h);
    app.scroll_back = app.scroll_back.min(max_back);
    let end = total - app.scroll_back;
    let start = end.saturating_sub(h);
    let visible: Vec<Line> = lines[start..end].to_vec();
    f.render_widget(Paragraph::new(visible), body);
    if app.scroll_back > 0 {
        let tag = " ↓ PgDn ";
        let w = tag.width() as u16;
        if body.width > w {
            f.render_widget(Paragraph::new(Span::styled(tag, th.selected())), Rect::new(body.x + body.width - w, body.y + body.height - 1, w, 1));
        }
    }

    draw_input(f, app, input, cursor);

    // footer
    let line = if let Some((t, _)) = &app.toast {
        Line::from(Span::styled(fit(t, footer.width as usize), th.accent_style().add_modifier(Modifier::BOLD)))
    } else if app.generating {
        let sp = SPINNER[app.tick % SPINNER.len()];
        Line::from(vec![Span::styled(format!("{sp} "), th.accent_style()), Span::styled("Menjawab… Esc untuk berhenti", th.dim())])
    } else {
        Line::from(Span::styled(fit(if footer.width >= 66 { "/ perintah · Alt+Enter baris baru · PgUp/PgDn gulir · Ctrl+C keluar" } else { "/ perintah · Alt+Enter baris baru · Ctrl+C keluar" }, footer.width as usize), th.dim()))
    };
    f.render_widget(Paragraph::new(line), footer);
    input
}

// ---------- palet "/" ----------

fn draw_palette(f: &mut Frame, app: &App, area: Rect, input: Rect) {
    let Some(items) = app.palette() else { return };
    let th = app.th;
    // Tampilkan sebanyak mungkin command sesuai ruang di atas kotak input (bergulir bila tidak muat).
    let shown = items.len().min(40);
    let h = (shown as u16 + 2).min(input.y.saturating_sub(area.y)).max(3);
    let shown = (h as usize).saturating_sub(2).max(1);
    let w = input.width.min(66);
    let rect = Rect::new(input.x, input.y - h.min(input.y - area.y), w, h);
    f.render_widget(Clear, rect);
    let sel = app.palette_sel.min(items.len() - 1);
    let title = if items.len() > (h as usize).saturating_sub(2) { format!(" Perintah {}/{} ", sel + 1, items.len()) } else { " Perintah ".to_string() };
    let block = Block::bordered().border_type(BorderType::Rounded).border_style(Style::default().fg(th.accent())).title(Line::from(Span::styled(title, th.bold())));
    let inner = block.inner(rect);
    f.render_widget(block, rect);

    let start = if sel >= shown { sel + 1 - shown } else { 0 };
    let name_w = items.iter().map(|c| c.name.width() + 1 + c.args_hint.as_ref().map(|a| a.width() + 1).unwrap_or(0)).max().unwrap_or(8).min(22) + 1;
    let mut lines = Vec::new();
    for (i, c) in items.iter().enumerate().skip(start).take(shown) {
        let name = match &c.args_hint {
            Some(a) => format!("/{} {}", c.name, a),
            None => format!("/{}", c.name),
        };
        let tag = if c.is_custom() { " [kustom]" } else { "" };
        let row = format!(" {}{}{}", pad_to(&fit(&name, name_w), name_w), c.desc, tag);
        let row = pad_to(&fit(&row, inner.width as usize), inner.width as usize);
        let style = if i == sel { th.selected() } else { th.base() };
        lines.push(Line::from(Span::styled(row, style)));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

// ---------- overlay ----------

fn modal_block(app: &App, title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(app.th.accent()))
        .title(Line::from(Span::styled(format!(" {title} "), app.th.bold())))
}

fn draw_overlay(f: &mut Frame, app: &App, area: Rect, cursor: &mut Option<(u16, u16)>) {
    let th = app.th;
    match &app.overlay {
        None => {}
        Some(Overlay::Picker(p)) => draw_picker(f, app, p, area, cursor),
        Some(Overlay::Prompt(p)) => draw_prompt(f, app, p, area, cursor),
        Some(Overlay::Confirm { text, .. }) => {
            let w = area.width.min(56);
            let rows = plain_rows(text, (w as usize).saturating_sub(4));
            let rect = centered(area, w, rows.len() as u16 + 4);
            f.render_widget(Clear, rect);
            let block = modal_block(app, "Konfirmasi");
            let inner = block.inner(rect);
            f.render_widget(block, rect);
            let mut lines: Vec<Line> = rows.into_iter().map(|r| Line::from(format!(" {r}"))).collect();
            lines.push(Line::default());
            lines.push(Line::from(vec![Span::raw(" "), Span::styled("[y]", th.accent_style().add_modifier(Modifier::BOLD)), Span::raw(" Ya    "), Span::styled("[n]", th.accent_style().add_modifier(Modifier::BOLD)), Span::raw(" Batal")]));
            f.render_widget(Paragraph::new(lines), inner);
        }
        Some(Overlay::Permission(p)) => draw_permission(f, app, p, area),
        Some(Overlay::Help) => draw_help(f, app, area),
    }
}

fn draw_permission(f: &mut Frame, app: &App, p: &PermState, area: Rect) {
    let th = app.th;
    let w = area.width.min(72);
    let inner_w = (w as usize).saturating_sub(4).max(8);
    let title_style = if p.danger { Style::default().fg(th.danger()).add_modifier(Modifier::BOLD) } else { th.bold() };

    let mut lines: Vec<Line> = vec![Line::from(Span::styled(fit(&format!(" Folder kerja: {}", app.root.display()), inner_w), th.dim())), Line::default()];
    for r in plain_rows(&p.desc.title, inner_w - 1) {
        lines.push(Line::from(Span::styled(format!(" {r}"), title_style)));
    }
    let option_lines = 4;
    let budget = (area.height as usize).saturating_sub(lines.len() + option_lines + 5).clamp(2, 14);
    if let Some(d) = &p.desc.detail {
        lines.push(Line::default());
        let rows: Vec<String> = d.lines().flat_map(|l| if l.is_empty() { vec![String::new()] } else { plain_rows(l, inner_w - 4) }).collect();
        for r in rows.iter().take(budget) {
            lines.push(Line::from(vec![Span::styled(" │ ", th.dim()), Span::raw(r.clone())]));
        }
        if rows.len() > budget {
            lines.push(Line::from(vec![Span::styled(" │ ", th.dim()), Span::styled(format!("… {} baris lagi", rows.len() - budget), th.dim())]));
        }
    }
    lines.push(Line::default());
    let key = |k: &str| Span::styled(format!(" [{k}] "), th.accent_style().add_modifier(Modifier::BOLD));
    lines.push(Line::from(vec![key("y"), Span::raw("Izinkan sekali")]));
    if p.can_always {
        lines.push(Line::from(vec![key("a"), Span::raw(format!("Selalu izinkan {} (sesi ini)", p.call.name))]));
    }
    lines.push(Line::from(vec![key("n"), Span::raw("Tolak (Esc)")]));

    let h = (lines.len() as u16 + 2).min(area.height);
    let rect = centered(area, w, h);
    f.render_widget(Clear, rect);
    let title = if p.danger { "⚠ Izin diperlukan" } else { "Izin diperlukan" };
    let block = modal_block(app, title);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    f.render_widget(Paragraph::new(lines), inner);
}

fn draw_picker(f: &mut Frame, app: &App, p: &Picker, area: Rect, cursor: &mut Option<(u16, u16)>) {
    let th = app.th;
    let vis = p.visible();
    let w = area.width.min(66);
    let want_rows = vis.len().clamp(1, 12) as u16;
    let rect = centered(area, w, (want_rows + 5).min(area.height));
    f.render_widget(Clear, rect);
    let block = modal_block(app, &p.title);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    if inner.height < 3 {
        return;
    }
    let filt = p.filter.text();
    let first = if filt.is_empty() {
        Line::from(vec![Span::styled("› ", th.accent_style()), Span::styled("ketik untuk mencari", th.dim())])
    } else {
        Line::from(vec![Span::styled("› ", th.accent_style()), Span::raw(fit(&filt, inner.width as usize - 2))])
    };
    f.render_widget(Paragraph::new(first), Rect::new(inner.x, inner.y, inner.width, 1));
    *cursor = Some((inner.x + 2 + (filt.width() as u16).min(inner.width.saturating_sub(3)), inner.y));

    let list_h = (inner.height as usize).saturating_sub(2);
    let list_rect = Rect::new(inner.x, inner.y + 1, inner.width, list_h as u16);
    let mut lines: Vec<Line> = Vec::new();
    if p.loading {
        lines.push(Line::from(Span::styled(format!(" {} Memuat daftar…", SPINNER[app.tick % SPINNER.len()]), th.dim())));
    } else {
        if let Some(e) = &p.error {
            for r in plain_rows(&format!("Galat: {e}"), inner.width as usize - 2) {
                lines.push(Line::from(Span::styled(format!(" {r}"), Style::default().fg(th.danger()))));
            }
            lines.push(Line::from(Span::styled(" Ketik ID model lalu Enter untuk memakainya manual.", th.dim())));
        }
        if vis.is_empty() && p.error.is_none() {
            for r in plain_rows(&p.empty_text, inner.width as usize - 2) {
                lines.push(Line::from(Span::styled(format!(" {r}"), th.dim())));
            }
        }
        let sel = p.sel.min(vis.len().saturating_sub(1));
        let room = list_h.saturating_sub(lines.len()).max(1);
        let start = if sel >= room { sel + 1 - room } else { 0 };
        for (i, it) in vis.iter().enumerate().skip(start).take(room) {
            let iw = inner.width as usize;
            let detail = fit(&it.detail, iw / 2);
            let label = fit(&it.label, iw.saturating_sub(detail.width() + 3));
            let gap = iw.saturating_sub(label.width() + detail.width() + 2);
            let text = format!(" {label}{}{detail} ", " ".repeat(gap));
            let style = if i == sel { th.selected() } else { th.base() };
            lines.push(Line::from(Span::styled(text, style)));
        }
    }
    f.render_widget(Paragraph::new(lines), list_rect);
    let hint = fit("↑↓ pilih · Enter ok · Esc batal", inner.width as usize);
    f.render_widget(Paragraph::new(Span::styled(hint, th.dim())), Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1));
}

fn draw_prompt(f: &mut Frame, app: &App, p: &PromptState, area: Rect, cursor: &mut Option<(u16, u16)>) {
    let th = app.th;
    let w = area.width.min(64);
    let hint_rows = plain_rows(&p.hint, (w as usize).saturating_sub(4));
    let rect = centered(area, w, hint_rows.len() as u16 + 6);
    f.render_widget(Clear, rect);
    let block = modal_block(app, &p.title);
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let mut lines: Vec<Line> = hint_rows.into_iter().map(|r| Line::from(Span::styled(format!(" {r}"), th.dim()))).collect();
    lines.push(Line::default());
    let text = p.input.text();
    let shown = if p.masked { "•".repeat(text.chars().count()) } else { text.clone() };
    let avail = (inner.width as usize).saturating_sub(4);
    let tail: String = if shown.width() > avail { shown.chars().rev().take(avail).collect::<Vec<_>>().into_iter().rev().collect() } else { shown };
    lines.push(Line::from(vec![Span::styled(" › ", th.accent_style()), Span::raw(tail.clone())]));
    let input_y = inner.y + lines.len() as u16 - 1;
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(" Enter lanjut · Esc batal", th.dim())));
    f.render_widget(Paragraph::new(lines), inner);
    *cursor = Some((inner.x + 3 + tail.width() as u16, input_y));
}

fn draw_help(f: &mut Frame, app: &App, area: Rect) {
    let th = app.th;
    let mut lines: Vec<Line> = Vec::new();
    let head = |t: &str| Line::from(Span::styled(t.to_string(), th.accent_style().add_modifier(Modifier::BOLD)));
    lines.push(head("Tombol"));
    for (k, d) in [
        ("Enter", "kirim pesan"),
        ("Alt+Enter", "baris baru (juga Ctrl+J)"),
        ("/", "buka daftar perintah"),
        ("Esc", "hentikan jawaban / tutup"),
        ("PgUp PgDn", "gulir percakapan"),
        ("Ctrl+W Ctrl+U", "hapus kata / baris"),
        ("y / a / n", "saat diminta izin: sekali / selalu / tolak"),
        ("Ctrl+C", "keluar (menampilkan cara melanjutkan sesi)"),
    ] {
        lines.push(Line::from(vec![Span::styled(format!(" {:<14}", k), th.bold()), Span::raw(d.to_string())]));
    }
    lines.push(Line::default());
    lines.push(head("Perintah"));
    for c in &app.commands {
        let name = match &c.args_hint {
            Some(a) => format!("/{} {}", c.name, a),
            None => format!("/{}", c.name),
        };
        let tag = if c.is_custom() { " [kustom]" } else { "" };
        lines.push(Line::from(vec![Span::styled(format!(" {:<16}", fit(&name, 15)), th.bold()), Span::raw(format!("{}{}", c.desc, tag))]));
    }
    let w = area.width.min(78);
    let max_h = area.height.saturating_sub(2).max(5);
    let truncated = lines.len() as u16 + 2 > max_h;
    let h = (lines.len() as u16 + 2).min(max_h);
    let rect = centered(area, w, h);
    f.render_widget(Clear, rect);
    let block = modal_block(app, "Bantuan · Esc untuk menutup");
    let inner = block.inner(rect);
    f.render_widget(block, rect);
    let mut shown: Vec<Line> = lines.into_iter().take(inner.height as usize).collect();
    if truncated {
        if let Some(last) = shown.last_mut() {
            *last = Line::from(Span::styled("… perbesar terminal untuk melihat semua", th.dim()));
        }
    }
    f.render_widget(Paragraph::new(shown), inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{AppEvent, RunOptions};
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    fn screen(term: &Terminal<TestBackend>) -> String {
        let buf = term.backend().buffer();
        let mut out = String::new();
        for y in 0..buf.area.height {
            let mut row = String::new();
            for x in 0..buf.area.width {
                row.push_str(buf[(x, y)].symbol());
            }
            out.push_str(row.trim_end());
            out.push('\n');
        }
        out
    }

    fn mk() -> (App, tempfile::TempDir, std::sync::MutexGuard<'static, ()>, tokio::sync::mpsc::UnboundedReceiver<AppEvent>) {
        let g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("ZVX_CONFIG_DIR", dir.path().join("c"));
        std::env::set_var("ZVX_DATA_DIR", dir.path().join("d"));
        for v in ["OPENAI_API_KEY", "ANTHROPIC_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "OPENROUTER_API_KEY", "GROQ_API_KEY", "TOGETHER_API_KEY", "MISTRAL_API_KEY", "DEEPSEEK_API_KEY", "XAI_API_KEY"] {
            std::env::remove_var(v);
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(RunOptions { continue_last: false, session: None, model: None }, tx);
        app.th = crate::tui::theme::Theme::plain();
        (app, dir, g, rx)
    }

    fn render(app: &mut App, w: u16, h: u16) -> String {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, app)).unwrap();
        screen(&t)
    }

    fn typ(app: &mut App, s: &str) {
        for c in s.chars() {
            app.on_term(Event::Key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)));
        }
    }

    #[tokio::test]
    async fn home_shows_ascii_art_and_connect_hint() {
        let (mut app, _d, _g, _rx) = mk();
        let s = render(&mut app, 80, 30);
        assert!(s.contains("█████"), "banner ASCII harus tampil:\n{s}");
        assert!(s.contains("Terminal AI untuk semua provider"));
        assert!(s.contains("/connect"));
        assert!(s.contains("Tanyakan apa saja"));
    }

    #[tokio::test]
    async fn home_adapts_to_phone_and_tiny_sizes() {
        let (mut app, _d, _g, _rx) = mk();
        let phone = render(&mut app, 44, 40);
        assert!(phone.lines().all(|l| l.chars().count() <= 44));
        assert!(phone.contains("█"), "banner bertumpuk di layar sempit:\n{phone}");
        let small = render(&mut app, 40, 14);
        assert!(small.contains("ZVX AI CLI"), "teks polos bila ruang sempit:\n{small}");
        let tiny = render(&mut app, 8, 3);
        assert!(tiny.contains("ZVX") && tiny.contains("kecil"), "pesan terminal kecil:\n{tiny}");
    }

    #[tokio::test]
    async fn slash_shows_every_command_in_palette() {
        let (mut app, _d, _g, _rx) = mk();
        typ(&mut app, "/");
        let s = render(&mut app, 80, 60);
        let names: Vec<String> = app.commands.iter().map(|c| format!("/{}", c.name)).collect();
        assert!(names.len() >= 23);
        for name in &names {
            assert!(s.contains(name.as_str()), "{name} harus muncul di palet:\n{s}");
        }
        typ(&mut app, "mod");
        let s = render(&mut app, 80, 60);
        assert!(s.contains("/models") && !s.contains("/sessions"), "palet harus menyempit:\n{s}");
    }

    #[tokio::test]
    async fn palette_scrolls_to_reach_every_command_on_short_screens() {
        let (mut app, _d, _g, _rx) = mk();
        typ(&mut app, "/");
        let s = render(&mut app, 80, 24);
        assert!(s.contains("/help") && s.contains("Perintah 1/"), "indikator posisi:\n{s}");
        assert!(!s.contains("/exit"), "layar pendek tidak muat semuanya sekaligus");
        app.on_term(Event::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))); // loncat ke command terakhir
        let s = render(&mut app, 80, 24);
        assert!(s.contains("/exit") && s.contains("Perintah 23/23"), "bisa digulir sampai akhir:\n{s}");
    }

    #[tokio::test]
    async fn permission_overlay_and_tool_lines_render() {
        use crate::chat::ToolCall;
        use crate::tui::app::{Overlay, PermState, ToolStatus};
        let (mut app, _d, _g, _rx) = mk();
        let call = ToolCall { id: "1".into(), name: "make_dir".into(), arguments: serde_json::json!({"path": "proyek/baru"}), signature: None };
        app.items.push(Item::User("buat folder".into()));
        app.items.push(Item::Tool { id: "1".into(), title: "Membuat folder proyek/baru".into(), status: ToolStatus::Ok, output: "Folder dibuat.".into() });
        app.items.push(Item::Tool { id: "2".into(), title: "Menulis file x.txt".into(), status: ToolStatus::Error, output: "path di luar folder kerja".into() });
        app.items.push(Item::Tool { id: "3".into(), title: "Membuat folder b".into(), status: ToolStatus::Denied, output: "Ditolak".into() });
        app.cache = vec![None; 4];
        let s = render(&mut app, 70, 24);
        assert!(s.contains("⚙ Membuat folder proyek/baru") && s.contains("✓"), "{s}");
        assert!(s.contains("✖ galat") && s.contains("path di luar folder kerja"), "galat tool selalu menampilkan penyebabnya:\n{s}");
        assert!(s.contains("⊘ ditolak"));
        assert!(!s.contains("Folder dibuat."), "output sukses disembunyikan sampai /details");
        app.show_details = true;
        assert!(render(&mut app, 70, 24).contains("Folder dibuat."));

        app.overlay = Some(Overlay::Permission(PermState { desc: crate::tools::describe(&call), call: call.clone(), can_always: true, danger: false }));
        let s = render(&mut app, 70, 24);
        assert!(s.contains("Izin diperlukan") && s.contains("Membuat folder proyek/baru"), "{s}");
        assert!(s.contains("[y]") && s.contains("[a]") && s.contains("[n]") && s.contains("Folder kerja:"));

        let cmd = ToolCall { id: "9".into(), name: "run_command".into(), arguments: serde_json::json!({"command": "rm -rf build"}), signature: None };
        app.overlay = Some(Overlay::Permission(PermState { desc: crate::tools::describe(&cmd), call: cmd, can_always: false, danger: true }));
        let s = render(&mut app, 70, 24);
        assert!(s.contains("⚠ Izin diperlukan") && s.contains("rm -rf build") && !s.contains("[a]"), "{s}");
        assert!(s.lines().all(|l| l.chars().count() <= 70));
    }

    #[tokio::test]
    async fn chat_screen_renders_markdown_notice_and_scroll_hint() {
        let (mut app, _d, _g, _rx) = mk();
        app.session.title = "Belajar Rust".into();
        app.items.push(Item::User("Apa itu ownership?".into()));
        app.items.push(Item::Assistant("Ini **ownership**:\n- satu\n- dua\n```rust\nlet x = 1;\n```".into()));
        app.items.push(Item::Error("koneksi putus".into()));
        app.cache = vec![None; 3];
        let s = render(&mut app, 60, 22);
        assert!(s.contains("ZVX AI") && s.contains("Belajar Rust"));
        assert!(s.contains("▌ Apa itu ownership?"));
        assert!(s.contains("Ini ownership:") && s.contains("• satu"));
        assert!(s.contains("│ let x = 1;"));
        assert!(s.contains("✖ Galat: koneksi putus"));

        for i in 0..30 {
            app.items.push(Item::Notice(format!("catatan {i}")));
            app.cache.push(None);
        }
        app.scroll_back = 5;
        let s = render(&mut app, 60, 22);
        assert!(s.contains("PgDn"), "indikator gulir:\n{s}");
    }

    #[tokio::test]
    async fn modals_render_inside_bounds() {
        let (mut app, _d, _g, _rx) = mk();
        app.run_command("help", "");
        let s = render(&mut app, 50, 24);
        assert!(s.contains("Bantuan") && s.contains("/sessions"));
        app.on_term(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        app.run_command("connect", "");
        let s = render(&mut app, 50, 24);
        assert!(s.contains("Hubungkan provider") && s.contains("OpenAI") && s.contains("URL kustom"));
        assert!(s.lines().all(|l| l.chars().count() <= 50));
        app.on_term(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
        app.run_command("delete", "");
        let s = render(&mut app, 50, 24);
        assert!(s.contains("Konfirmasi") && s.contains("[y]"));
    }

    #[tokio::test]
    async fn api_key_prompt_never_shows_the_key() {
        let (mut app, _d, _g, _rx) = mk();
        app.run_command("connect", "");
        typ(&mut app, "openai");
        app.on_term(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
        typ(&mut app, "sk-super-rahasia");
        let s = render(&mut app, 70, 24);
        assert!(!s.contains("sk-super-rahasia"), "kunci tidak boleh tampil:\n{s}");
        assert!(s.contains("••••"));
    }

    #[test]
    fn plain_rows_wrap_on_words_not_mid_word() {
        let rows = plain_rows("Command /tolong tidak dikenal. Ketik / untuk melihat daftar", 20);
        assert!(rows.iter().all(|r| r.width() <= 20), "{rows:?}");
        assert_eq!(rows.join(" "), "Command /tolong tidak dikenal. Ketik / untuk melihat daftar");
        assert_eq!(plain_rows("a\n\nb", 10), vec!["a", "", "b"]);
        assert_eq!(plain_rows("aaaaaaaaaa", 4), vec!["aaaa", "aaaa", "aa"]);
    }

    #[test]
    fn fit_respects_display_width() {
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit("日本語", 5), "日本…");
        assert_eq!(fit("ok", 5), "ok");
    }
}
