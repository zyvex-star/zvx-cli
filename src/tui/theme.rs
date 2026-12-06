use ratatui::style::{Color, Modifier, Style};

type Rgb = (u8, u8, u8);
/// (nama, label Indonesia, aksen, aksen kedua, cadangan 16 warna untuk keduanya)
pub type ThemeDef = (&'static str, &'static str, Rgb, Rgb, Color, Color);

pub const THEMES: [ThemeDef; 6] = [
    ("teal", "Teal (bawaan ZVX)", (39, 217, 208), (76, 169, 255), Color::Cyan, Color::Blue),
    ("biru", "Biru", (76, 169, 255), (150, 120, 255), Color::LightBlue, Color::Magenta),
    ("hijau", "Hijau", (110, 220, 140), (39, 217, 208), Color::Green, Color::Cyan),
    ("ungu", "Ungu", (180, 140, 255), (76, 169, 255), Color::Magenta, Color::Blue),
    ("oranye", "Oranye", (255, 170, 80), (255, 107, 107), Color::Yellow, Color::Red),
    ("mono", "Monokrom (tanpa warna)", (255, 255, 255), (200, 200, 200), Color::Reset, Color::Reset),
];

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub color: bool,
    pub truecolor: bool,
    pub name: &'static str,
    a1: (u8, u8, u8),
    a2: (u8, u8, u8),
    f1: Color,
    f2: Color,
}

impl Theme {
    fn base_support() -> (bool, bool) {
        let color = std::env::var_os("NO_COLOR").is_none();
        let ct = std::env::var("COLORTERM").unwrap_or_default().to_lowercase();
        (color, ct.contains("truecolor") || ct.contains("24bit"))
    }

    pub fn named(name: &str) -> Self {
        let (color, truecolor) = Self::base_support();
        let t = THEMES.iter().find(|t| t.0 == name).unwrap_or(&THEMES[0]);
        Self { color: color && t.0 != "mono", truecolor, name: t.0, a1: t.2, a2: t.3, f1: t.4, f2: t.5 }
    }

    pub fn detect() -> Self {
        Self::named("teal")
    }

    /// Tanpa warna sama sekali (tes dan NO_COLOR).
    pub fn plain() -> Self {
        let mut t = Self::named("mono");
        t.color = false;
        t.truecolor = false;
        t
    }

    fn pick(&self, rgb: (u8, u8, u8), fallback: Color) -> Color {
        if !self.color {
            Color::Reset
        } else if self.truecolor {
            Color::Rgb(rgb.0, rgb.1, rgb.2)
        } else {
            fallback
        }
    }

    pub fn accent(&self) -> Color {
        self.pick(self.a1, self.f1)
    }
    pub fn accent2(&self) -> Color {
        self.pick(self.a2, self.f2)
    }
    pub fn muted(&self) -> Color {
        self.pick((146, 155, 170), Color::DarkGray)
    }
    pub fn danger(&self) -> Color {
        self.pick((255, 107, 107), Color::Red)
    }
    pub fn ok(&self) -> Color {
        self.pick((120, 220, 150), Color::Green)
    }

    /// Warna bertahap dari aksen ke aksen kedua (t = 0..1).
    pub fn gradient(&self, t: f32) -> Color {
        if !self.color {
            return Color::Reset;
        }
        if !self.truecolor {
            return if t < 0.5 { self.f1 } else { self.f2 };
        }
        let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
        Color::Rgb(l(self.a1.0, self.a2.0), l(self.a1.1, self.a2.1), l(self.a1.2, self.a2.2))
    }

    pub fn base(&self) -> Style {
        Style::default()
    }
    pub fn dim(&self) -> Style {
        Style::default().fg(self.muted())
    }
    pub fn accent_style(&self) -> Style {
        Style::default().fg(self.accent())
    }
    pub fn bold(&self) -> Style {
        Style::default().add_modifier(Modifier::BOLD)
    }
    pub fn selected(&self) -> Style {
        if self.color {
            Style::default().fg(Color::Black).bg(self.accent()).add_modifier(Modifier::BOLD)
        } else {
            Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
        }
    }
}
