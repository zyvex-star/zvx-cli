//! Editor teks multibaris untuk kotak input (dan kolom isian di overlay).

use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone, Default)]
pub struct TextBuf {
    chars: Vec<char>,
    cur: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub start: usize,
    pub end: usize,
    pub newline_after: bool,
}

fn cw(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

impl TextBuf {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn from_text(s: &str) -> Self {
        let chars: Vec<char> = s.chars().collect();
        let cur = chars.len();
        Self { chars, cur }
    }
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }
    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }
    pub fn len(&self) -> usize {
        self.chars.len()
    }
    pub fn cursor(&self) -> usize {
        self.cur
    }
    pub fn clear(&mut self) {
        self.chars.clear();
        self.cur = 0;
    }
    pub fn set(&mut self, s: &str) {
        *self = Self::from_text(s);
    }

    pub fn insert_char(&mut self, c: char) {
        self.chars.insert(self.cur, c);
        self.cur += 1;
    }
    /// Teks tempel: normalisasi CRLF dan buang karakter kontrol selain newline/tab.
    pub fn insert_str(&mut self, s: &str) {
        for c in s.replace("\r\n", "\n").replace('\r', "\n").chars() {
            if c == '\n' || c == '\t' || !c.is_control() {
                self.insert_char(if c == '\t' { ' ' } else { c });
            }
        }
    }
    pub fn backspace(&mut self) {
        if self.cur > 0 {
            self.cur -= 1;
            self.chars.remove(self.cur);
        }
    }
    pub fn delete(&mut self) {
        if self.cur < self.chars.len() {
            self.chars.remove(self.cur);
        }
    }
    pub fn left(&mut self) {
        self.cur = self.cur.saturating_sub(1);
    }
    pub fn right(&mut self) {
        if self.cur < self.chars.len() {
            self.cur += 1;
        }
    }
    pub fn home(&mut self) {
        while self.cur > 0 && self.chars[self.cur - 1] != '\n' {
            self.cur -= 1;
        }
    }
    pub fn end(&mut self) {
        while self.cur < self.chars.len() && self.chars[self.cur] != '\n' {
            self.cur += 1;
        }
    }
    /// Ctrl+U: hapus dari awal baris sampai kursor.
    pub fn kill_to_line_start(&mut self) {
        let end = self.cur;
        self.home();
        self.chars.drain(self.cur..end);
    }
    /// Ctrl+W: hapus kata sebelum kursor.
    pub fn delete_word_back(&mut self) {
        let end = self.cur;
        while self.cur > 0 && self.chars[self.cur - 1].is_whitespace() {
            self.cur -= 1;
        }
        while self.cur > 0 && !self.chars[self.cur - 1].is_whitespace() {
            self.cur -= 1;
        }
        self.chars.drain(self.cur..end);
    }

    /// Pecah teks menjadi baris tampilan dengan lebar `width` kolom.
    pub fn rows(&self, width: usize) -> Vec<Row> {
        let width = width.max(1);
        let mut rows = Vec::new();
        let (mut start, mut w) = (0usize, 0usize);
        for (i, &c) in self.chars.iter().enumerate() {
            if c == '\n' {
                rows.push(Row { start, end: i, newline_after: true });
                start = i + 1;
                w = 0;
                continue;
            }
            let cwid = cw(c);
            if w + cwid > width && i > start {
                rows.push(Row { start, end: i, newline_after: false });
                start = i;
                w = 0;
            }
            w += cwid;
        }
        rows.push(Row { start, end: self.chars.len(), newline_after: false });
        rows
    }

    pub fn row_text(&self, r: &Row) -> String {
        self.chars[r.start..r.end].iter().collect()
    }

    /// Posisi kursor (baris, kolom) pada tata letak `width`.
    pub fn cursor_pos(&self, width: usize) -> (usize, usize) {
        let rows = self.rows(width);
        let last = rows.len() - 1;
        for (i, r) in rows.iter().enumerate() {
            let inside = self.cur >= r.start && self.cur < r.end;
            let at_end = self.cur == r.end && (i == last || r.newline_after);
            if inside || at_end {
                let col = self.chars[r.start..self.cur].iter().map(|&c| cw(c)).sum();
                return (i, col);
            }
        }
        (last, 0)
    }

    fn move_vertical(&mut self, width: usize, delta: isize) -> bool {
        let rows = self.rows(width);
        let (row, col) = self.cursor_pos(width);
        let target = row as isize + delta;
        if target < 0 || target as usize >= rows.len() {
            return false;
        }
        let r = rows[target as usize];
        let mut acc = 0;
        let mut idx = r.start;
        while idx < r.end {
            let w = cw(self.chars[idx]);
            if acc + w > col {
                break;
            }
            acc += w;
            idx += 1;
        }
        self.cur = idx;
        true
    }
    pub fn up(&mut self, width: usize) -> bool {
        self.move_vertical(width, -1)
    }
    pub fn down(&mut self, width: usize) -> bool {
        self.move_vertical(width, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_basics_with_unicode() {
        let mut b = TextBuf::new();
        for c in "héllo".chars() {
            b.insert_char(c);
        }
        b.left();
        b.backspace();
        assert_eq!(b.text(), "hélo");
        b.home();
        b.delete();
        assert_eq!(b.text(), "élo");
    }

    #[test]
    fn wraps_and_tracks_cursor() {
        let b = TextBuf::from_text("abcdef");
        let rows = b.rows(4);
        assert_eq!(rows.len(), 2);
        assert_eq!(b.row_text(&rows[0]), "abcd");
        assert_eq!(b.cursor_pos(4), (1, 2));
    }

    #[test]
    fn newline_rows_and_vertical_moves() {
        let mut b = TextBuf::from_text("ab\ncdef");
        assert_eq!(b.cursor_pos(10), (1, 4));
        assert!(b.up(10));
        assert_eq!(b.cursor_pos(10), (0, 2));
        assert!(b.down(10));
        assert!(!b.down(10));
    }

    #[test]
    fn paste_normalizes_newlines() {
        let mut b = TextBuf::new();
        b.insert_str("a\r\nb\rc\x07d");
        assert_eq!(b.text(), "a\nb\ncd");
    }

    #[test]
    fn word_and_line_kill() {
        let mut b = TextBuf::from_text("satu dua tiga");
        b.delete_word_back();
        assert_eq!(b.text(), "satu dua ");
        b.kill_to_line_start();
        assert_eq!(b.text(), "");
    }

    #[test]
    fn wide_chars_count_two_columns() {
        let b = TextBuf::from_text("日本語");
        assert_eq!(b.rows(4).len(), 2);
    }
}
