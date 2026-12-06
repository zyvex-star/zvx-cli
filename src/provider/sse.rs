//! Parser Server-Sent Events yang aman untuk potongan byte sembarang (termasuk UTF-8 terbelah).

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            self.line(&line, &mut out);
        }
        out
    }

    fn line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            self.dispatch(out);
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, value) = match line.split_once(':') {
            Some((f, v)) => (f, v.strip_prefix(' ').unwrap_or(v)),
            None => (line, ""),
        };
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data.push(value.to_string()),
            _ => {}
        }
    }

    fn dispatch(&mut self, out: &mut Vec<SseEvent>) {
        if self.data.is_empty() && self.event.is_none() {
            return;
        }
        out.push(SseEvent { event: self.event.take(), data: self.data.join("\n") });
        self.data.clear();
    }

    /// Dipanggil saat aliran berakhir: proses sisa baris tanpa newline.
    pub fn finish(&mut self) -> Vec<SseEvent> {
        let mut out = Vec::new();
        if !self.buf.is_empty() {
            let rest = std::mem::take(&mut self.buf);
            let s = String::from_utf8_lossy(&rest).into_owned();
            self.line(s.trim_end_matches('\r'), &mut out);
        }
        self.dispatch(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_split_anywhere() {
        let raw = "event: a\ndata: {\"x\":1}\n\ndata: dua\ndata: baris\n\n: komentar\n\n";
        for cut in 1..raw.len() {
            let mut p = SseParser::default();
            let mut evs = p.push(&raw.as_bytes()[..cut]);
            evs.extend(p.push(&raw.as_bytes()[cut..]));
            evs.extend(p.finish());
            assert_eq!(evs.len(), 2, "cut={cut}");
            assert_eq!(evs[0].event.as_deref(), Some("a"));
            assert_eq!(evs[0].data, "{\"x\":1}");
            assert_eq!(evs[1].data, "dua\nbaris");
        }
    }

    #[test]
    fn utf8_split_across_chunks_is_intact() {
        let raw = "data: halo dunia 😀 é\n\n".as_bytes();
        let mut p = SseParser::default();
        let mut evs = Vec::new();
        for b in raw {
            evs.extend(p.push(&[*b]));
        }
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].data, "halo dunia 😀 é");
    }

    #[test]
    fn handles_crlf_and_trailing_event_without_blank_line() {
        let mut p = SseParser::default();
        let mut evs = p.push(b"data: satu\r\n\r\ndata: dua");
        evs.extend(p.finish());
        assert_eq!(evs.iter().map(|e| e.data.as_str()).collect::<Vec<_>>(), vec!["satu", "dua"]);
    }
}
