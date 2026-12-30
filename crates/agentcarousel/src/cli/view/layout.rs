//! Human output only. Measure plain cells before applying terminal palette colors.
use super::safe;
use console::{measure_text_width as cells, Term};
use unicode_segmentation::UnicodeSegmentation;

/// One human stream at the time of drawing. Refresh after resize. Width in
/// cells, color only on enabled terminals, ASCII for C/POSIX or dumb terminals.
/// No layout state or control bytes belong in serialized records.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    pub(crate) width: usize,
    color: bool,
    pub(crate) ascii: bool,
}

/// Presentation cues, never verdicts. Supply readable text even with a mark.
/// Review includes unknown or missing evidence. Proposed and Duplicate are
/// inventory states. Compare describes direction, never improvement.
#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Pass,
    Fail,
    Warn,
    Review,
    Proposed,
    Duplicate,
    Compare,
}

impl Layout {
    pub(crate) fn plain(width: usize) -> Self {
        Self {
            width,
            color: false,
            ascii: false,
        }
    }
    pub(crate) fn stdout() -> Self {
        Self::stream(Term::stdout(), console::colors_enabled())
    }
    pub(crate) fn stderr() -> Self {
        Self::stream(Term::stderr(), console::colors_enabled_stderr())
    }
    fn stream(term: Term, enabled: bool) -> Self {
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .into_iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty());
        let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
        Self {
            width: term.size().1 as usize,
            color: enabled && term.is_term() && !dumb && std::env::var_os("NO_COLOR").is_none(),
            ascii: dumb || matches!(locale.as_deref(), Some("C" | "POSIX")),
        }
    }

    fn paint(self, code: &str, text: &str) -> String {
        let text = safe(text);
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text
        }
    }

    pub(crate) fn separator(self) -> &'static str {
        if self.ascii {
            "|"
        } else {
            "·"
        }
    }

    pub(crate) fn heading(self, text: &str) -> String {
        self.paint("1;36", text)
    }
    pub(crate) fn identifier(self, text: &str) -> String {
        self.paint("35", text)
    }
    pub(crate) fn metadata(self, text: &str) -> String {
        self.paint("2", text)
    }
    pub(crate) fn command(self, text: &str) -> String {
        self.heading(text)
    }

    pub(crate) fn status(self, mark: Mark, text: &str) -> String {
        let (symbol, plain, code) = match mark {
            Mark::Pass => ("✓", "[PASS]", "1;32"),
            Mark::Fail => ("✗", "[FAIL]", "1;31"),
            Mark::Warn => ("⚠", "[WARN]", "1;33"),
            Mark::Review => ("?", "[REVIEW]", "1;33"),
            Mark::Proposed => ("+", "+", "1;36"),
            Mark::Duplicate => ("=", "=", "2"),
            Mark::Compare => ("→", "->", "36"),
        };
        let prefix = if self.ascii || !self.color {
            plain
        } else {
            symbol
        };
        let indent = " ".repeat(cells(prefix) + 1);
        let mut out = self.paint(code, prefix);
        for (i, line) in lines(&safe(text), self.width.saturating_sub(indent.len()))
            .iter()
            .enumerate()
        {
            if i == 0 {
                out.push(' ');
            } else {
                out.push('\n');
                out.push_str(&indent);
            }
            out.push_str(&self.paint(code, line));
        }
        out
    }

    /// Raw completed successes and population in the same units. A zero
    /// denominator or impossible count has no rate. Never clamp to success.
    pub(crate) fn rate(self, n: u64, d: u64) -> String {
        if d == 0 || n > d {
            return if self.ascii { "N/A" } else { "—" }.into();
        }
        let tenths = (u128::from(n) * 1000 + u128::from(d) / 2) / u128::from(d);
        Self::percent(&format!("{n}/{d}"), tenths, n > 0, n < d)
    }

    /// Render a finite unit score from its shortest round-trip decimal.
    /// Reject invalid scores. Use the fourth fractional digit for half-up.
    pub(crate) fn decimal(score: f32) -> Option<String> {
        if !(0.0..=1.0).contains(&score) {
            return None;
        }
        let raw = score.abs().to_string();
        let digits = raw.split_once('.').map_or("", |(_, f)| f);
        let first_four = digits
            .bytes()
            .chain(std::iter::repeat(b'0'))
            .take(4)
            .fold(0u128, |n, c| n * 10 + u128::from(c - b'0'));
        let tenths = if score == 1.0 {
            1000
        } else {
            (first_four + 5) / 10
        };
        Some(Self::percent(&raw, tenths, score > 0.0, score < 1.0))
    }

    fn percent(raw: &str, tenths: u128, positive: bool, incomplete: bool) -> String {
        let percent = match tenths {
            0 if positive => ">0".into(),
            1000 if incomplete => "<100".into(),
            t if t % 10 == 0 => (t / 10).to_string(),
            t => format!("{}.{}", t / 10, t % 10),
        };
        format!("{raw} [{percent}%]")
    }

    /// A label plus one atomic value, optionally preceded by a baseline.
    /// Keep long identifiers and rates intact even below their natural width.
    pub(crate) fn field(self, label: &str, value: &str, previous: Option<&str>) -> String {
        self.styled_field(label, self.paint("1", value), previous)
    }

    /// Wrap long evidence values by display cells, escaping controls before styling.
    pub(crate) fn detail_field(self, label: &str, value: &str) -> String {
        let width = self.width.saturating_sub(4);
        let value = safe(value);
        if cells(&value) <= width {
            return self.field(label, &value, None);
        }
        let parts = lines(&value, width)
            .into_iter()
            .map(|s| self.paint("1", &s))
            .collect::<Vec<_>>();
        format!("  {}\n    {}", safe(label), parts.join("\n    "))
    }

    /// Project and suite references use the same cell layout as other fields.
    pub(crate) fn identifier_field(self, label: &str, value: &str) -> String {
        self.styled_field(label, self.identifier(value), None)
    }

    fn styled_field(self, label: &str, value: String, previous: Option<&str>) -> String {
        let label = safe(label);
        let pad = 22usize.saturating_sub(cells(&label)).max(2);
        let key = format!("  {label}{}", " ".repeat(pad));
        let row = format!("{key}{value}");
        let mut out = if self.width < 60 || cells(&row) > self.width {
            format!(
                "  {}\n    {value}",
                lines(&label, self.width.saturating_sub(2)).join("\n  ")
            )
        } else {
            row
        };
        if let Some(old) = previous {
            let old = self.paint("1", old);
            let arrow = self.status(Mark::Compare, "Latest");
            let column = if old.ends_with(" pp)") { 28usize } else { 16 };
            let gap = " ".repeat(column.saturating_sub(cells(&old)).max(2));
            let both = format!("{key}Previous  {old}{gap}{arrow}  {value}");
            if self.width >= 100 && cells(&both) <= self.width {
                return both;
            }
            let prior = format!("    Previously  {old}");
            if cells(&prior) <= self.width {
                out.push_str(&format!("\n{prior}"));
            } else {
                out.push_str(&format!("\n    Previously\n    {old}"));
            }
        }
        out
    }

    /// Cumulative counts for one plan. Suppress inconsistent events rather
    /// than presenting impossible progress. No animation or escape sequences.
    pub(crate) fn progress(self, done: usize, passed: usize, planned: usize) -> Option<String> {
        if passed > done || done > planned || planned == 0 {
            return None;
        }
        let done = format!("Completed {}", self.rate(done as u64, planned as u64));
        let passed = format!("Passed {}", self.rate(passed as u64, planned as u64));
        Some(
            if self.width < 60 || cells(&done) + cells(&passed) + 2 > self.width {
                format!("{done}\n{passed}")
            } else {
                format!("{done}  {passed}")
            },
        )
    }
}

// Prose only. Preserve extended graphemes when there is no word boundary.
fn lines(text: &str, width: usize) -> Vec<String> {
    let mut result = vec![];
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && cells(&line) + 1 + cells(word) > width {
            result.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        if cells(word) <= width {
            line.push_str(word);
            continue;
        }
        let mut used = 0;
        for g in word.graphemes(true) {
            if used > 0 && used + cells(g) > width {
                result.push(std::mem::take(&mut line));
                used = 0;
            }
            line.push_str(g);
            used += cells(g);
        }
    }
    result.push(line);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_and_rejected_counts() {
        let ui = Layout::plain(80);
        for (n, d, expected) in [
            (4, 5, "4/5 [80%]"),
            (59, 60, "59/60 [98.3%]"),
            (11, 12, "11/12 [91.7%]"),
            (79, 80, "79/80 [98.8%]"),
            (0, 5, "0/5 [0%]"),
            (0, 0, "—"),
            (6, 5, "—"),
            (1999, 2000, "1999/2000 [<100%]"),
            (1, 2001, "1/2001 [>0%]"),
            (1, 2000, "1/2000 [0.1%]"),
        ] {
            assert_eq!(ui.rate(n, d), expected);
        }
        assert!(ui.rate(u64::MAX, u64::MAX).ends_with(" [100%]"));
        assert_eq!(Layout::decimal(0.925).as_deref(), Some("0.925 [92.5%]"));
        assert_eq!(Layout::decimal(0.9875).as_deref(), Some("0.9875 [98.8%]"));
        assert_eq!(Layout::decimal(f32::NAN), None);
        assert_eq!(ui.progress(8, 9, 10), None);
        assert_eq!(ui.progress(11, 9, 10), None);
        assert_eq!(ui.progress(0, 0, 0), None);
    }

    #[test]
    fn terminal_snapshots() {
        for width in [44, 80, 100, 120, 160] {
            let plain = Layout::plain(width);
            let ui = Layout {
                color: true,
                ..plain
            };
            let old = ui.rate(4, 5);
            let new = ui.rate(5, 5);
            let name = "配送 e\u{301} 👩‍💻";
            assert_eq!(cells(name), 9);
            let row = ui.field(name, &new, Some(&old));
            let expected = match width {
                44 => "  配送 e\u{301} 👩‍💻\n    5/5 [100%]\n    Previously  4/5 [80%]",
                80 => "  配送 e\u{301} 👩‍💻             5/5 [100%]\n    Previously  4/5 [80%]",
                _ => {
                    "  配送 e\u{301} 👩‍💻             Previous  4/5 [80%]       → Latest  5/5 [100%]"
                }
            };
            assert_eq!(console::strip_ansi_codes(&row), expected);
            assert_eq!(
                plain.field(name, &new, Some(&old)),
                expected.replace('→', "->")
            );
            assert_eq!(
                row,
                expected
                    .replace(&old, &format!("\x1b[1m{old}\x1b[0m"))
                    .replace(&new, &format!("\x1b[1m{new}\x1b[0m"))
                    .replace("→ Latest", "\x1b[36m→\x1b[0m \x1b[36mLatest\x1b[0m")
            );
            let progress = ui.progress(59, 58, 60).unwrap();
            assert_eq!(
                progress,
                if width == 44 {
                    "Completed 59/60 [98.3%]\nPassed 58/60 [96.7%]"
                } else {
                    "Completed 59/60 [98.3%]  Passed 58/60 [96.7%]"
                }
            );
            let long = ui.status(Mark::Fail, &"配送👩‍💻e\u{301}".repeat(40));
            for line in row.lines().chain(long.lines()).chain(progress.lines()) {
                assert!(cells(line) <= width, "{line}");
            }
            assert_eq!(long.matches("👩‍💻").count(), 40);
            assert_eq!(
                ui.command("agc show delayed-shipment"),
                "\x1b[1;36magc show delayed-shipment\x1b[0m"
            );
            assert_eq!(ui.identifier("agent@12"), "\x1b[35magent@12\x1b[0m");
            assert_eq!(ui.metadata("Recorded"), "\x1b[2mRecorded\x1b[0m");
            let ascii = Layout {
                ascii: true,
                ..plain
            };
            assert_eq!(ascii.rate(0, 0), "N/A");
            for (mark, symbol, label, code) in [
                (Mark::Pass, "✓", "[PASS]", "1;32"),
                (Mark::Fail, "✗", "[FAIL]", "1;31"),
                (Mark::Warn, "⚠", "[WARN]", "1;33"),
                (Mark::Review, "?", "[REVIEW]", "1;33"),
                (Mark::Proposed, "+", "+", "1;36"),
                (Mark::Duplicate, "=", "=", "2"),
                (Mark::Compare, "→", "->", "36"),
            ] {
                assert_eq!(
                    ui.status(mark, "Test"),
                    format!("\x1b[{code}m{symbol}\x1b[0m \x1b[{code}mTest\x1b[0m")
                );
                assert_eq!(ascii.status(mark, "Test"), format!("{label} Test"));
                assert_eq!(plain.status(mark, "Test"), format!("{label} Test"));
            }
        }
        assert_eq!(
            Layout::plain(44).status(Mark::Fail, "Handle a delayed shipment before closing"),
            "[FAIL] Handle a delayed shipment before\n       closing"
        );
        assert_eq!(
            Layout::plain(80).identifier("\x1b]8;;bad\x07\r\n\u{202e}\u{9b}31m"),
            r"\u{1b}]8;;bad\u{7}\r\n\u{202e}\u{9b}31m"
        );
    }
}
