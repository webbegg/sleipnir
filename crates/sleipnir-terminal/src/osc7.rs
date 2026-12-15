//! OSC 7, the shell's current folder (`ESC ] 7 ; file://host/path BEL` or `… ESC \`), which
//! the VT engine leaves unhandled: a small scanner beside it that sees the same bytes, keeps
//! its place across chunks, and gives the path, percent-decoded.

/// The longest OSC the scanner keeps; a longer one is skipped to its end.
const MAX_OSC: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ground,
    /// After ESC, outside an OSC.
    Esc,
    /// Inside an OSC, collecting.
    Osc,
    /// After ESC inside an OSC: `\` ends it.
    OscEsc,
}

/// Finds OSC 7 sequences in a stream of output chunks.
#[derive(Debug)]
pub(crate) struct Osc7 {
    state: State,
    buf: Vec<u8>,
    /// The OSC being collected ran past [`MAX_OSC`]: skip it to its end.
    overflow: bool,
}

impl Default for Osc7 {
    fn default() -> Self {
        Osc7 { state: State::Ground, buf: Vec::new(), overflow: false }
    }
}

impl Osc7 {
    /// Scans `bytes`, calling `found` with the index just past each complete OSC 7 and the
    /// folder it names.
    pub(crate) fn feed(&mut self, bytes: &[u8], mut found: impl FnMut(usize, String)) {
        for (i, &b) in bytes.iter().enumerate() {
            let mut found = |path: String| found(i + 1, path);
            match (self.state, b) {
                (State::Ground, 0x1b) => self.state = State::Esc,
                (State::Ground, _) => {}
                (State::Esc, b']') => {
                    self.state = State::Osc;
                    self.buf.clear();
                    self.overflow = false;
                }
                (State::Esc, 0x1b) => {}
                (State::Esc, _) => self.state = State::Ground,
                (State::Osc, 0x07) => self.end(&mut found),
                (State::Osc, 0x1b) => self.state = State::OscEsc,
                // CAN and SUB abort a sequence.
                (State::Osc, 0x18 | 0x1a) => self.state = State::Ground,
                (State::Osc, _) => {
                    if self.buf.len() < MAX_OSC {
                        self.buf.push(b);
                    } else {
                        self.overflow = true;
                    }
                }
                (State::OscEsc, b'\\') => self.end(&mut found),
                // ESC then anything else ends the OSC unfinished and begins a new escape.
                (State::OscEsc, b']') => {
                    self.state = State::Osc;
                    self.buf.clear();
                    self.overflow = false;
                }
                (State::OscEsc, 0x1b) => self.state = State::Esc,
                (State::OscEsc, _) => self.state = State::Ground,
            }
        }
    }

    fn end(&mut self, found: &mut impl FnMut(String)) {
        self.state = State::Ground;
        if !self.overflow
            && let Some(uri) = self.buf.strip_prefix(b"7;")
            && let Some(path) = folder(uri)
        {
            found(path);
        }
        self.buf.clear();
    }
}

/// The path of a `file://host/path` URI, percent-decoded; none for another scheme, a
/// relative path, or bytes that aren't UTF-8.
fn folder(uri: &[u8]) -> Option<String> {
    let rest = uri.strip_prefix(b"file://")?;
    let path = &rest[rest.iter().position(|&b| b == b'/')?..];
    let mut out = Vec::with_capacity(path.len());
    let mut i = 0;
    while i < path.len() {
        let b = path[i];
        let hex = |c: u8| (c as char).to_digit(16);
        if b == b'%'
            && let (Some(hi), Some(lo)) = (path.get(i + 1).and_then(|&c| hex(c)), path.get(i + 2).and_then(|&c| hex(c)))
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    let path = String::from_utf8(out).ok()?;
    (!path.chars().any(char::is_control)).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<String> {
        let mut osc = Osc7::default();
        let mut seen = Vec::new();
        for chunk in chunks {
            osc.feed(chunk, |_, p| seen.push(p));
        }
        seen
    }

    #[test]
    fn osc7_bel_and_st_terminated() {
        assert_eq!(scan(&[b"a\x1b]7;file://mac/Users/me\x07b"]), ["/Users/me"]);
        assert_eq!(scan(&[b"\x1b]7;file://mac/tmp/x\x1b\\"]), ["/tmp/x"]);
        assert_eq!(scan(&[b"\x1b]7;file:///no/host\x07"]), ["/no/host"]);
    }

    #[test]
    fn osc7_across_chunks() {
        assert_eq!(scan(&[b"\x1b", b"]", b"7;file://h/a", b"/b\x1b", b"\\"]), ["/a/b"]);
        let bytes = b"x\x1b]7;file://h/split/here\x07y";
        for at in 0..bytes.len() {
            assert_eq!(scan(&[&bytes[..at], &bytes[at..]]), ["/split/here"], "split at {at}");
        }
    }

    #[test]
    fn osc7_percent_decoded() {
        assert_eq!(scan(&[b"\x1b]7;file://h/My%20Files/caf%C3%A9\x07"]), ["/My Files/caf\u{e9}"]);
        assert_eq!(scan(&[b"\x1b]7;file://h/100%zz\x07"]), ["/100%zz"], "a bad escape stays");
    }

    #[test]
    fn osc7_ignores_other_and_bad_sequences() {
        assert!(scan(&[b"\x1b]2;title\x07\x1b]8;;http://x\x07"]).is_empty());
        assert!(scan(&[b"\x1b]7;http://h/x\x07"]).is_empty(), "not file://");
        assert!(scan(&[b"\x1b]7;file://host-only\x07"]).is_empty(), "no path");
        assert!(scan(&[b"\x1b]7;file://h/a\x18\x1b]7;file://h/b\x07"]) == ["/b"], "CAN aborts");
        assert!(scan(&[b"\x1b]7;file://h/a%0Ab\x07"]).is_empty(), "no control characters");
        let long = [b"\x1b]7;file://h/".as_slice(), &[b'a'; MAX_OSC], b"\x07\x1b]7;file://h/ok\x07"].concat();
        assert_eq!(scan(&[&long]), ["/ok"], "an overlong OSC is skipped, the next one read");
    }
}
