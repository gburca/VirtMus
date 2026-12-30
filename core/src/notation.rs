//! How raised and lowered parts of a text are typed, for chords, and how
//! they are written in the SVG.
//!
//! `C^maj7` has a raised "maj7", and `V_7` a lowered 7. The part ends at a
//! space, or at the same sign again: `G^sus4^/D`. A backslash before one of
//! these characters, or before a space, takes away its meaning.

use roxmltree::Node;

/// How large the letters of a raised or lowered part are, compared to the
/// others.
pub(crate) const SMALL: f32 = 0.65;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Line,
    Raised,
    Lowered,
}

impl Level {
    /// What starts and ends it when typing.
    fn sign(self) -> &'static str {
        match self {
            Level::Line => "",
            Level::Raised => "^",
            Level::Lowered => "_",
        }
    }
}

/// The parts of a text. None of them is empty, and no two in a row have the
/// same level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parts(Vec<(Level, String)>);

impl Parts {
    fn push(&mut self, level: Level, text: &str) {
        match self.0.last_mut() {
            _ if text.is_empty() => {}
            Some((last, all)) if *last == level => all.push_str(text),
            _ => self.0.push((level, text.to_string())),
        }
    }

    /// Reads what was typed.
    pub fn parse(typed: &str) -> Self {
        let mut parts = Self::default();
        let mut level = Level::Line;
        let mut letters = typed.trim().chars().peekable();
        while let Some(c) = letters.next() {
            let mut toggle = |to| {
                level = if level == to { Level::Line } else { to };
            };
            let c = match c {
                '^' => {
                    toggle(Level::Raised);
                    continue;
                }
                '_' => {
                    toggle(Level::Lowered);
                    continue;
                }
                ' ' => {
                    level = Level::Line;
                    c
                }
                '\\' => letters
                    .next_if(|c| matches!(c, '^' | '_' | '\\' | ' '))
                    .unwrap_or(c),
                c => c,
            };
            parts.push(level, c.encode_utf8(&mut [0; 4]));
        }
        parts
    }

    /// The parts as they would be typed.
    pub fn typed(&self) -> String {
        let mut out = String::new();
        let mut before = Level::Line;
        for (i, (level, text)) in self.0.iter().enumerate() {
            out += match level {
                // A space ends it already.
                Level::Line if text.starts_with(' ') => "",
                Level::Line => before.sign(),
                _ => level.sign(),
            };
            let mut letters = text.chars().peekable();
            while let Some(c) = letters.next() {
                let special = match c {
                    '^' | '_' => true,
                    ' ' => *level != Level::Line,
                    // Only where it would change what comes next.
                    '\\' => match letters.peek() {
                        Some(next) => matches!(next, '^' | '_' | '\\' | ' '),
                        None => i + 1 < self.0.len(),
                    },
                    _ => false,
                };
                if special {
                    out.push('\\');
                }
                out.push(c);
            }
            before = *level;
        }
        out
    }

    /// Whether there is nothing to see.
    pub fn is_blank(&self) -> bool {
        self.0.iter().all(|(_, text)| text.trim().is_empty())
    }

    /// Whether all of it is on the line.
    pub fn is_plain(&self) -> bool {
        self.0.iter().all(|(level, _)| *level == Level::Line)
    }

    /// Whether it starts with letters that aren't on the line.
    pub(crate) fn starts_small(&self) -> bool {
        self.0
            .first()
            .is_some_and(|(level, _)| *level != Level::Line)
    }

    /// What goes in a `<text>`. `prefix` is that of the SVG's elements.
    pub(crate) fn svg(&self, prefix: &str) -> String {
        let part = |(level, text): &(Level, String)| {
            let text = escape(text);
            let shift = match level {
                Level::Line => return text,
                Level::Raised => "super",
                Level::Lowered => "sub",
            };
            format!(
                "<{prefix}tspan style=\"baseline-shift:{shift}; \
                 font-size:{}%;\">{text}</{prefix}tspan>",
                SMALL * 100.0
            )
        };
        self.0.iter().map(part).collect()
    }

    /// Reads a `<text>`. `None` if it has anything that `svg` doesn't write,
    /// because that would be lost.
    pub(crate) fn read(text: Node) -> Option<Self> {
        let mut parts = Self::default();
        for n in text.children() {
            if n.is_text() {
                parts.push(Level::Line, n.text()?);
            } else {
                let level = level(n)?;
                for n in n.children() {
                    parts.push(level, n.text().filter(|_| n.is_text())?);
                }
            }
        }
        // Space around the text isn't shown.
        if let Some((_, first)) = parts.0.first_mut() {
            *first = first.trim_start().to_string();
        }
        if let Some((_, last)) = parts.0.last_mut() {
            *last = last.trim_end().to_string();
        }
        parts.0.retain(|(_, text)| !text.is_empty());
        Some(parts)
    }
}

/// The level of a `<tspan>` that has nothing else to it.
fn level(n: Node) -> Option<Level> {
    // SVG editors give everything an id.
    let known = |name| matches!(name, "style" | "id");
    if n.tag_name().name() != "tspan"
        || !n.attributes().all(|a| known(a.name()))
    {
        return None;
    }
    let (mut level, mut small) = (None, false);
    let style = n.attribute("style")?;
    for declaration in style.split(';').filter(|d| !d.trim().is_empty()) {
        let (name, value) = declaration.split_once(':')?;
        match (name.trim(), value.trim()) {
            ("baseline-shift", "super") => level = Some(Level::Raised),
            ("baseline-shift", "sub") => level = Some(Level::Lowered),
            ("font-size", "65%") => small = true,
            _ => return None,
        }
    }
    level.filter(|_| small)
}

/// Raise or lower the selected part of what's being typed, or start doing so
/// at the cursor. Returns the new text, and where its selection starts and
/// ends. All positions are in bytes.
pub fn shift(
    typed: &str,
    (from, to): (usize, usize),
    level: Level,
) -> (String, (usize, usize)) {
    let sign = level.sign();
    let (before, rest) = typed.split_at(from);
    let (selected, after) = rest.split_at(to - from);
    if selected.is_empty() {
        let at = from + sign.len();
        return (format!("{before}{sign}{after}"), (at, at));
    }
    let inside = selected.replace("\\ ", " ").replace(' ', "\\ ");
    // It ends by itself at a space or the end of the text.
    let end = if after.is_empty() || after.starts_with(' ') {
        ""
    } else {
        sign
    };
    let at = from + sign.len();
    let selection = (at, at + inside.len());
    (format!("{before}{sign}{inside}{end}{after}"), selection)
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use Level::{Line, Lowered, Raised};

    fn parts(all: &[(Level, &str)]) -> Parts {
        Parts(all.iter().map(|(l, t)| (*l, t.to_string())).collect())
    }

    #[test]
    fn typed_chords() {
        for (typed, all) in [
            ("C^maj7", &[(Line, "C"), (Raised, "maj7")][..]),
            ("G^sus4^/D", &[(Line, "G"), (Raised, "sus4"), (Line, "/D")]),
            (
                "C^7 F_2",
                &[(Line, "C"), (Raised, "7"), (Line, " F"), (Lowered, "2")],
            ),
            ("x^2_1", &[(Line, "x"), (Raised, "2"), (Lowered, "1")]),
            (r"C^add\ 9", &[(Line, "C"), (Raised, "add 9")]),
            (r"a\^b\_c", &[(Line, "a^b_c")]),
            (r"a\b\", &[(Line, r"a\b\")]),
            (r"a\\^b", &[(Line, r"a\"), (Raised, "b")]),
            (r"a\\\b", &[(Line, r"a\\b")]),
            ("^7", &[(Raised, "7")]),
        ] {
            assert_eq!(Parts::parse(typed), parts(all), "{typed}");
            assert_eq!(parts(all).typed(), typed);
        }
        // Signs that change nothing.
        assert_eq!(Parts::parse(" C^^7^ "), parts(&[(Line, "C7")]));
        assert_eq!(Parts::parse("C^7^ F").typed(), "C^7 F");
        assert!(Parts::parse("^_ ").is_blank());
        assert!(Parts::parse(r"\^").is_plain());
    }

    #[test]
    fn every_text_can_be_typed_again() {
        let letters = ['a', ' ', '\\', '^', '_'];
        for i in 0..5_usize.pow(6) {
            let text: String =
                (0..6).map(|n| letters[i / 5_usize.pow(n) % 5]).collect();
            let parsed = Parts::parse(&text);
            let again = Parts::parse(&parsed.typed());
            // Space at the end of a text isn't shown.
            let ends = |t: &str| t.ends_with(' ');
            if parsed.0.last().is_none_or(|(_, t)| !ends(t))
                && parsed.0.first().is_none_or(|(_, t)| !t.starts_with(' '))
            {
                assert_eq!(again, parsed, "{text:?}");
            }
        }
    }

    #[test]
    fn shifting_the_selection() {
        let raise = |typed, selection| shift(typed, selection, Raised);
        assert_eq!(raise("C", (1, 1)), ("C^".into(), (2, 2)));
        assert_eq!(raise("Cmaj7", (1, 5)), ("C^maj7".into(), (2, 6)));
        assert_eq!(raise("Gsus4/D", (1, 5)), ("G^sus4^/D".into(), (2, 6)));
        assert_eq!(raise("C7 F", (1, 2)), ("C^7 F".into(), (2, 3)));
        assert_eq!(raise("Cadd 9", (1, 6)), (r"C^add\ 9".into(), (2, 8)));
        assert_eq!(shift("V7", (1, 2), Lowered), ("V_7".into(), (2, 3)));
        // Sharps have more than one byte.
        assert_eq!(raise("F♯7", (4, 5)), ("F♯^7".into(), (5, 6)));
    }
}
