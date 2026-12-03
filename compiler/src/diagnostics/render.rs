//! 共通診断表示。位置番号はソースのスカラー列、下線だけは表示セル幅で計算する。

use super::{Applicability, Presentation, SourceFile, SourceId, Span};
use std::fmt::Write;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorChoice {
    #[default]
    Auto,
    Always,
    Never,
}
impl ColorChoice {
    pub fn enabled(self, is_terminal: bool, no_color: bool) -> bool {
        match self {
            Self::Auto => is_terminal && !no_color,
            Self::Always => true,
            Self::Never => false,
        }
    }
}

/// sourcesの順序がSourceIdに対応する。関連診断の順序を変えずに描画する。
pub struct Renderer<'a> {
    pub sources: &'a [SourceFile<'a>],
    pub color: bool,
}

impl Renderer<'_> {
    fn paint(&self, text: &str, code: &str) -> String {
        if self.color {
            format!("\x1b[{code}m{text}\x1b[0m")
        } else {
            text.to_owned()
        }
    }
    pub fn diagnostic(&self, diagnostic: &crate::Diagnostic) -> String {
        let mut out = String::new();
        self.error(&mut out, diagnostic, false);
        out
    }
    fn error(&self, out: &mut String, diagnostic: &crate::Diagnostic, note: bool) {
        let presentation = diagnostic.presentation.as_deref();
        self.header(
            out,
            diagnostic.line,
            diagnostic.column,
            diagnostic.message(),
            presentation,
            if note { "note" } else { "" },
        );
        self.details(out, diagnostic.line, diagnostic.column, presentation);
        for related in &diagnostic.related {
            self.error(out, related, true);
        }
    }
    pub fn warning(&self, warning: &crate::Warning) -> String {
        let mut out = String::new();
        let message = match &warning.allowed_reason {
            Some(reason) => format!("{} {reason}", warning.message()),
            None => warning.message().to_owned(),
        };
        self.header(
            &mut out,
            warning.line,
            warning.column,
            &message,
            warning.presentation.as_deref(),
            if warning.allowed_reason.is_some() {
                "allowed"
            } else {
                "warn"
            },
        );
        self.details(
            &mut out,
            warning.line,
            warning.column,
            warning.presentation.as_deref(),
        );
        for note in &warning.related {
            self.error(&mut out, note, true);
        }
        out
    }
    /// ソースを持たないツール診断も同じ表示入口を使う。外部ツールの出力は解析しない。
    pub fn tool(message: impl std::fmt::Display, rule: &str) -> String {
        format!("suz: {message} [{rule}]")
    }
    fn header(
        &self,
        out: &mut String,
        line: usize,
        column: usize,
        message: &str,
        presentation: Option<&Presentation>,
        level: &str,
    ) {
        let file = presentation.and_then(|p| p.file).unwrap_or(SourceId(0));
        let name = self
            .sources
            .get(file.0)
            .map(|s| safe(s.name))
            .unwrap_or_else(|| format!("<source:{}>", file.0));
        let located = line != 0 && column != 0 && presentation.is_none_or(|p| p.file.is_some());
        let message = safe(message);
        let line = if level == "note" {
            if located {
                format!("  note: {name}:{line}:{column}: {message}")
            } else {
                format!("  note: {message}")
            }
        } else {
            let prefix = if level.is_empty() {
                String::new()
            } else {
                format!("{level}: ")
            };
            if located {
                format!("{name}:{line}:{column}: {prefix}{message}")
            } else {
                format!("suz: {prefix}{message}")
            }
        };
        writeln!(
            out,
            "{}",
            self.paint(
                &line,
                if level == "warn" || level == "allowed" {
                    "33"
                } else if level == "note" {
                    "36"
                } else {
                    "31"
                }
            )
        )
        .unwrap();
    }
    fn details(
        &self,
        out: &mut String,
        line: usize,
        column: usize,
        presentation: Option<&Presentation>,
    ) {
        let Some(presentation) = presentation else {
            return;
        };
        if let Some(label) = &presentation.primary {
            let focus = presentation
                .file
                .filter(|file| *file == label.span.file)
                .and_then(|file| self.sources.get(file.0))
                .and_then(|source| source.offset(line, column));
            self.quote(out, &label.span, &label.text, focus);
        }
        for help in &presentation.helps {
            let qualifier = if help.applicability == Applicability::Maybe {
                "consider "
            } else {
                ""
            };
            writeln!(
                out,
                "  {}",
                self.paint(&format!("help: {qualifier}{}", safe(&help.message)), "32")
            )
            .unwrap();
            for edit in &help.edits {
                let Some(source) = self.sources.get(edit.span.file.0) else {
                    continue;
                };
                if !valid(source, &edit.span) {
                    continue;
                }
                let (line, column) = source.position(edit.span.range.start).unwrap();
                let (end_line, end_column) = source.position(edit.span.range.end).unwrap();
                writeln!(
                    out,
                    "    {}:{line}:{column}-{end_line}:{end_column}: replace with {:?}",
                    safe(source.name),
                    edit.replacement
                )
                .unwrap();
            }
        }
    }
    fn quote(&self, out: &mut String, span: &Span, label: &str, focus: Option<usize>) {
        let Some(source) = self.sources.get(span.file.0) else {
            return;
        };
        if !valid(source, span) {
            return;
        }
        let first = source.line_index(span.range.start);
        // 半開区間の終端が行頭ならその行は引用しない。ゼロ長は始端行に置く。
        let last = source.line_index(if span.range.is_empty() {
            span.range.end
        } else {
            span.range.end - 1
        });
        let gutter = (last + 1).to_string().len();
        writeln!(out, "{:>gutter$} |", "").unwrap();
        self.line(out, source, (first, gutter), span, label, focus);
        if last > first {
            if last > first + 1 {
                writeln!(out, "{:>gutter$} | ...", "").unwrap();
            }
            self.line(out, source, (last, gutter), span, "", focus);
        }
    }
    fn line(
        &self,
        out: &mut String,
        source: &SourceFile<'_>,
        row: (usize, usize),
        span: &Span,
        label: &str,
        focus: Option<usize>,
    ) {
        let (line, gutter) = row;
        let start = source.starts[line];
        let end = source.line_end(line);
        let focus = focus
            .filter(|v| *v >= start && *v <= end)
            .unwrap_or(span.range.start.clamp(start, end));
        let mut units = std::collections::VecDeque::new();
        let (mut at, mut cell) = (start, 0);
        while at < end {
            let (ch, len) = super::source::scalar(&source.bytes[at..end]).unwrap();
            let (text, width) = match ch {
                Some('\t') => {
                    let width = 4 - cell % 4;
                    (" ".repeat(width), width)
                }
                Some(ch) if !visible(ch) => {
                    let text = format!("\\u{{{:x}}}", ch as u32);
                    let width = text.len();
                    (text, width)
                }
                Some(ch) => (ch.to_string(), ch.width().unwrap_or(1)),
                None => (format!("\\x{:02x}", source.bytes[at]), 4),
            };
            units.push_back((at, at + len, cell, width, text));
            cell += width;
            at += len;
            if at <= focus {
                while units.len() > 128 || units.front().is_some_and(|unit| cell - unit.2 > 40) {
                    units.pop_front();
                }
            } else if units.len() >= 256 || units.front().is_some_and(|unit| cell - unit.2 >= 120) {
                break;
            }
        }
        let units: Vec<_> = units.into_iter().collect();
        let point = units.partition_point(|unit| unit.1 <= focus);
        let focus_cell = units.get(point).map_or(cell, |unit| unit.2);
        let mut left = point;
        while left > 0 && point - left < 128 && focus_cell.saturating_sub(units[left - 1].2) <= 40 {
            left -= 1;
        }
        let origin = units.get(left).map_or(cell, |unit| unit.2);
        let mut right = left;
        while right < units.len()
            && right - left < 256
            && units[right].2 + units[right].3 <= origin + 120
        {
            right += 1;
        }
        // 幅0の列が長く続いても、主位置を窓内に保つ。
        if right <= point && point < units.len() {
            left = point;
            right = (point + 1).min(units.len());
        }
        let origin = units.get(left).map_or(cell, |unit| unit.2);
        let prefix = if left > 0 || units.first().is_some_and(|unit| unit.0 > start) {
            "... "
        } else {
            ""
        };
        let suffix = if right < units.len() || at < end {
            " ..."
        } else {
            ""
        };
        let text: String = units[left..right]
            .iter()
            .map(|unit| unit.4.as_str())
            .collect();
        writeln!(out, "{:>gutter$} | {prefix}{text}{suffix}", line + 1).unwrap();
        let start_cell = units
            .iter()
            .find(|unit| unit.1 > span.range.start.max(start))
            .map_or(cell, |unit| unit.2);
        let end_cell = units
            .iter()
            .take_while(|unit| unit.0 < span.range.end.min(end))
            .last()
            .map_or(start_cell, |unit| unit.2 + unit.3);
        let window_end = units.get(right).map_or(cell, |unit| unit.2);
        let marker_start = start_cell.clamp(origin, window_end);
        let marker_end = end_cell.clamp(marker_start, window_end);
        let indent = prefix.len() + marker_start - origin;
        let marker = "^".repeat((marker_end - marker_start).max(1));
        let label = if label.is_empty() {
            String::new()
        } else {
            format!(" {}", safe(label))
        };
        writeln!(
            out,
            "{:>gutter$} | {}{}{label}",
            "",
            " ".repeat(indent),
            self.paint(&marker, "31")
        )
        .unwrap();
    }
}

fn valid(source: &SourceFile<'_>, span: &Span) -> bool {
    span.range.start <= span.range.end && span.range.end <= source.bytes.len()
}

// 制御列・絵文字の結合制御は可視化し、端末による不可視の位置移動を防ぐ。
// 通常の結合文字はそのまま表示し、Unicodeのスカラー幅を使う。
fn visible(ch: char) -> bool {
    !ch.is_control()
        && !matches!(ch as u32,
        0x061c | 0x200b..=0x200f | 0x2028..=0x202e | 0x2060..=0x206f |
        0xfe0e..=0xfe0f | 0xfeff | 0x1f3fb..=0x1f3ff | 0xe0000..=0xe007f)
}

fn safe(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if visible(ch) {
            out.push(ch);
        } else {
            write!(out, "\\u{{{:x}}}", ch as u32).unwrap();
        }
    }
    out
}
