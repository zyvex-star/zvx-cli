//! ASCII art "ZVX AI CLI", dirakit dari font blok 5x5.

fn glyph(c: char) -> Option<[&'static str; 5]> {
    Some(match c {
        'Z' => ["█████", "   █ ", "  █  ", " █   ", "█████"],
        'V' => ["█   █", "█   █", "█   █", " █ █ ", "  █  "],
        'X' => ["█   █", " █ █ ", "  █  ", " █ █ ", "█   █"],
        'A' => [" ███ ", "█   █", "█████", "█   █", "█   █"],
        'I' => ["█████", "  █  ", "  █  ", "  █  ", "█████"],
        'C' => [" ████", "█    ", "█    ", "█    ", " ████"],
        'L' => ["█    ", "█    ", "█    ", "█    ", "█████"],
        ' ' => ["   ", "   ", "   ", "   ", "   "],
        _ => return None,
    })
}

pub fn compose(text: &str) -> Vec<String> {
    let mut rows = vec![String::new(); 5];
    let mut first = true;
    for c in text.chars() {
        let Some(g) = glyph(c) else { continue };
        for (r, row) in rows.iter_mut().enumerate() {
            if !first {
                row.push(' ');
            }
            row.push_str(g[r]);
        }
        first = false;
    }
    rows
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BannerMode {
    Wide,
    Stacked,
    Plain,
}

pub fn mode_for(width: u16, height: u16) -> BannerMode {
    if width >= 57 && height >= 18 {
        BannerMode::Wide
    } else if width >= 35 && height >= 26 {
        BannerMode::Stacked
    } else {
        BannerMode::Plain
    }
}

pub fn lines(mode: BannerMode) -> Vec<String> {
    match mode {
        BannerMode::Wide => compose("ZVX AI CLI"),
        BannerMode::Stacked => {
            let mut v = compose("ZVX");
            v.push(String::new());
            v.extend(compose("AI CLI"));
            v
        }
        BannerMode::Plain => vec!["ZVX AI CLI".to_string()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn widths_match_layout_thresholds() {
        let wide = lines(BannerMode::Wide);
        assert_eq!(wide.len(), 5);
        assert!(wide.iter().all(|l| l.width() == wide[0].width()));
        assert!(wide[0].width() <= 56, "lebar {}", wide[0].width());
        let st = lines(BannerMode::Stacked);
        assert!(st.iter().map(|l| l.width()).max().unwrap() <= 34);
    }

    #[test]
    fn mode_selection() {
        assert_eq!(mode_for(80, 30), BannerMode::Wide);
        assert_eq!(mode_for(45, 40), BannerMode::Stacked);
        assert_eq!(mode_for(45, 20), BannerMode::Plain);
        assert_eq!(mode_for(20, 40), BannerMode::Plain);
    }
}
