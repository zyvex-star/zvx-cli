//! Markdown dasar → baris terformat (tebal, miring, `kode`, judul, daftar, kutipan, blok kode),
//! dibungkus manual sesuai lebar terminal.

use super::theme::Theme;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthChar;

type StyledChars = Vec<(char, Style)>;

fn cw(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

/// Parse inline: **tebal**, *miring*, `kode`. Penanda yang belum tertutup (saat streaming) tetap aman.
fn inline(text: &str, base: Style, th: &Theme) -> StyledChars {
    let chars: Vec<char> = text.chars().collect();
    let (mut bold, mut italic, mut code) = (false, false, false);
    let mut out = Vec::with_capacity(chars.len());
    let style = |bold: bool, italic: bool, code: bool| {
        let mut s = base;
        if code {
            s = s.fg(th.accent2());
        }
        if bold {
            s = s.add_modifier(Modifier::BOLD);
        }
        if italic {
            s = s.add_modifier(Modifier::ITALIC);
        }
        s
    };
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            code = !code;
            i += 1;
            continue;
        }
        if !code {
            if c == '*' && chars.get(i + 1) == Some(&'*') {
                bold = !bold;
                i += 2;
                continue;
            }
            if c == '*' {
                let next_ok = chars.get(i + 1).map(|n| !n.is_whitespace()).unwrap_or(false);
                let prev_ok = i > 0 && !chars[i - 1].is_whitespace();
                if (!italic && next_ok) || (italic && prev_ok) {
                    italic = !italic;
                    i += 1;
                    continue;
                }
            }
        }
        out.push((c, style(bold, italic, code)));
        i += 1;
    }
    out
}

fn spans_from(chars: &[(char, Style)]) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let mut cur: Option<Style> = None;
    for &(c, s) in chars {
        if cur != Some(s) {
            if let Some(cs) = cur {
                spans.push(Span::styled(std::mem::take(&mut buf), cs));
            }
            cur = Some(s);
        }
        buf.push(c);
    }
    if let Some(cs) = cur {
        spans.push(Span::styled(buf, cs));
    }
    spans
}

/// Bungkus karakter bergaya per kata. `first` = awalan baris pertama, `indent` = lebar awalan lanjutan.
fn wrap(chars: &StyledChars, first: Vec<Span<'static>>, first_w: usize, indent: Vec<Span<'static>>, indent_w: usize, width: usize) -> Vec<Line<'static>> {
    let width = width.max(first_w.max(indent_w) + 4);
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut cur: StyledChars = Vec::new();
    let mut cur_w = 0usize;
    let mut is_first = true;

    let flush = |cur: &mut StyledChars, is_first: &mut bool, lines: &mut Vec<Line<'static>>| {
        let mut spans = if *is_first { first.clone() } else { indent.clone() };
        let mut body = std::mem::take(cur);
        while body.last().map(|(c, _)| *c == ' ').unwrap_or(false) {
            body.pop();
        }
        spans.extend(spans_from(&body));
        lines.push(Line::from(spans));
        *is_first = false;
    };
    let avail = |is_first: bool| width - if is_first { first_w } else { indent_w };

    let mut i = 0;
    while i < chars.len() {
        // satu "kata" = deretan non-spasi + spasi sesudahnya
        let start = i;
        while i < chars.len() && !chars[i].0.is_whitespace() {
            i += 1;
        }
        while i < chars.len() && chars[i].0 == ' ' {
            i += 1;
        }
        let word = &chars[start..i];
        let word_w: usize = word.iter().map(|(c, _)| cw(*c)).sum();
        let trimmed_w: usize = word.iter().rev().skip_while(|(c, _)| *c == ' ').map(|(c, _)| cw(*c)).sum();
        if cur_w + trimmed_w > avail(is_first) && !cur.is_empty() {
            flush(&mut cur, &mut is_first, &mut lines);
            cur_w = 0;
        }
        if trimmed_w > avail(is_first) {
            // kata lebih panjang dari baris: potong keras
            for &(c, s) in word {
                let w = cw(c);
                if cur_w + w > avail(is_first) && !cur.is_empty() {
                    flush(&mut cur, &mut is_first, &mut lines);
                    cur_w = 0;
                }
                cur.push((c, s));
                cur_w += w;
            }
        } else {
            cur.extend_from_slice(word);
            cur_w += word_w;
        }
    }
    flush(&mut cur, &mut is_first, &mut lines);
    lines
}

fn plain_spans(s: &str, style: Style) -> Vec<Span<'static>> {
    vec![Span::styled(s.to_string(), style)]
}

pub fn render(text: &str, width: usize, th: &Theme) -> Vec<Line<'static>> {
    let width = width.max(8);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut in_code = false;
    let base = th.base();
    let code_style = Style::default().fg(th.accent2());
    let bar = Style::default().fg(th.muted());

    for raw in text.split('\n') {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start();

        if trimmed.starts_with("```") {
            if !in_code {
                let lang = trimmed.trim_start_matches('`').trim();
                let label = if lang.is_empty() { "kode".to_string() } else { lang.to_string() };
                out.push(Line::from(vec![Span::styled("┌ ", bar), Span::styled(label, th.dim().add_modifier(Modifier::ITALIC))]));
            } else {
                out.push(Line::from(Span::styled("└", bar)));
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            let chars: StyledChars = line.chars().map(|c| (c, code_style)).collect();
            if chars.is_empty() {
                out.push(Line::from(Span::styled("│", bar)));
            } else {
                let w = width.saturating_sub(2);
                let mut rows: Vec<StyledChars> = vec![Vec::new()];
                let mut rw = 0;
                for (c, s) in chars {
                    let cwid = cw(c);
                    if rw + cwid > w && !rows.last().unwrap().is_empty() {
                        rows.push(Vec::new());
                        rw = 0;
                    }
                    rows.last_mut().unwrap().push((c, s));
                    rw += cwid;
                }
                for r in rows {
                    let mut spans = vec![Span::styled("│ ", bar)];
                    spans.extend(spans_from(&r));
                    out.push(Line::from(spans));
                }
            }
            continue;
        }
        if trimmed.is_empty() {
            out.push(Line::default());
            continue;
        }
        // garis pemisah
        if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-' || c == '*' || c == '_') && trimmed.chars().all(|c| c == trimmed.chars().next().unwrap()) {
            out.push(Line::from(Span::styled("─".repeat(width.min(40)), bar)));
            continue;
        }
        // judul
        let hashes = trimmed.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && trimmed.chars().nth(hashes) == Some(' ') {
            let content = trimmed[hashes..].trim();
            let st = Style::default().fg(th.accent()).add_modifier(Modifier::BOLD);
            out.extend(wrap(&inline(content, st, th), vec![], 0, vec![], 0, width));
            continue;
        }
        // kutipan
        if let Some(rest) = trimmed.strip_prefix('>') {
            let rest = rest.trim_start();
            let st = th.dim();
            out.extend(wrap(&inline(rest, st, th), vec![Span::styled("▎ ", bar)], 2, vec![Span::styled("▎ ", bar)], 2, width));
            continue;
        }
        // daftar
        let lead = line.len() - trimmed.len();
        let depth = (lead / 2).min(4);
        let pad = "  ".repeat(depth);
        if let Some(rest) = ["- ", "* ", "+ "].iter().find_map(|m| trimmed.strip_prefix(m)) {
            let first = vec![Span::styled(format!("{pad}• "), Style::default().fg(th.accent()))];
            let ind = plain_spans(&format!("{pad}  "), base);
            out.extend(wrap(&inline(rest, base, th), first, pad.len() + 2, ind, pad.len() + 2, width));
            continue;
        }
        let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && digits <= 3 && trimmed[digits..].starts_with(". ") {
            let marker = format!("{pad}{}. ", &trimmed[..digits]);
            let mw = marker.chars().count();
            let first = vec![Span::styled(marker, Style::default().fg(th.accent()))];
            let ind = plain_spans(&" ".repeat(mw), base);
            out.extend(wrap(&inline(&trimmed[digits + 2..], base, th), first, mw, ind, mw, width));
            continue;
        }
        out.extend(wrap(&inline(line, base, th), vec![], 0, vec![], 0, width));
    }
    // sembunyikan baris kosong berlebih di akhir
    while out.last().map(|l| l.spans.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(lines: &[Line]) -> Vec<String> {
        lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect()
    }
    fn th() -> Theme {
        Theme::plain()
    }

    #[test]
    fn wraps_words_to_width() {
        let l = plain(&render("satu dua tiga empat lima enam", 12, &th()));
        assert!(l.iter().all(|x| x.chars().count() <= 12), "{l:?}");
        assert_eq!(l.join(" "), "satu dua tiga empat lima enam");
    }

    #[test]
    fn markers_are_consumed_and_styled() {
        let lines = render("ini **tebal** dan `kode` serta *miring*", 60, &th());
        assert_eq!(plain(&lines), vec!["ini tebal dan kode serta miring"]);
        let bold = lines[0].spans.iter().find(|s| s.content == "tebal").unwrap();
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn lists_headings_and_code_blocks() {
        let md = "# Judul\n- satu\n- dua yang agak panjang sekali untuk dibungkus\n1. pertama\n```rust\nlet x = 1;\n```";
        let l = plain(&render(md, 20, &th()));
        assert_eq!(l[0], "Judul");
        assert_eq!(l[1], "• satu");
        assert!(l[3].starts_with("  "), "lanjutan daftar harus menjorok: {l:?}");
        assert!(l.iter().any(|x| x == "1. pertama"));
        assert!(l.iter().any(|x| x == "│ let x = 1;"));
        assert!(l.iter().any(|x| x.starts_with("┌ rust")));
    }

    #[test]
    fn unterminated_markers_and_long_words_do_not_panic() {
        let l = plain(&render("**belum tertutup dan `kode", 10, &th()));
        assert!(!l.is_empty());
        let l = plain(&render("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 10, &th()));
        assert!(l.iter().all(|x| x.chars().count() <= 10));
        let _ = render("", 10, &th());
        let _ = render("日本語のテキストを折り返す日本語のテキストを折り返す", 11, &th());
    }

    #[test]
    fn snake_case_is_not_italic() {
        let l = plain(&render("pakai nama_variabel_ini dan 2 * 3 * 4", 60, &th()));
        assert_eq!(l[0], "pakai nama_variabel_ini dan 2 * 3 * 4");
    }
}
