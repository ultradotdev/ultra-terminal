//! Absolute row coordinates survive viewport scrolling and bounded history eviction.
use crate::TerminalEngine;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

pub type Position = (u64, u16);
pub type Cells = ((u16, u16), (u16, u16));
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: Position,
    pub end: Position,
    pub alternate: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    first: u64,
    live: u64,
    top: u64,
    rows: u16,
    cols: u16,
    pub alternate: bool,
}
impl Viewport {
    pub(crate) fn new(screen: &vt100::Screen) -> Self {
        let (first, live) = screen.history_bounds();
        let (rows, cols) = screen.size();
        Self {
            first,
            live,
            top: live - screen.scrollback() as u64,
            rows,
            cols,
            alternate: screen.alternate_screen(),
        }
    }
    pub fn position(self, row: u16, col: u16) -> Position {
        (self.top + u64::from(row), col)
    }
    pub fn span(self, start: (u16, u16), end: (u16, u16)) -> Span {
        Span {
            start: self.position(start.0, start.1),
            end: self.position(end.0, end.1),
            alternate: self.alternate,
        }
    }
    pub fn contains(self, s: Span) -> bool {
        self.alternate == s.alternate
            && s.start.0.min(s.end.0) >= self.first
            && s.start.0.max(s.end.0) < self.live + self.rows as u64
    }
    pub fn clip(self, span: Span) -> Option<Cells> {
        let (a, b) = (span.start.min(span.end), span.start.max(span.end));
        if span.alternate != self.alternate
            || a.0 < self.first
            || b.0 < self.top
            || a.0 >= self.top + self.rows as u64
        {
            return None;
        }
        let project = |(r, c): Position| {
            if r < self.top {
                (0, 0)
            } else if r >= self.top + self.rows as u64 {
                (self.rows - 1, self.cols - 1)
            } else {
                ((r - self.top) as u16, c.min(self.cols - 1))
            }
        };
        Some((project(a), project(b)))
    }
    pub fn visible_matches(self, hits: &[Span], active: usize) -> Vec<(Cells, bool)> {
        let from = hits.partition_point(|h| h.end.0 < self.top);
        hits.iter()
            .enumerate()
            .skip(from)
            .take_while(|(_, h)| h.start.0 < self.top + self.rows as u64)
            .filter_map(|(i, h)| Some((self.clip(*h)?, i == active)))
            .collect()
    }
}
pub(crate) fn text(screen: &vt100::Screen, span: Span) -> Option<String> {
    let v = Viewport::new(screen);
    let (a, b) = (span.start.min(span.end), span.start.max(span.end));
    if v.alternate != span.alternate || a.0 < v.first || b.0 >= v.live + v.rows as u64 {
        return None;
    }
    let mut out = String::new();
    for row in a.0..=b.0 {
        let first = if row == a.0 { a.1 } else { 0 };
        let last = if row == b.0 { b.1 } else { v.cols - 1 };
        let mut spaces = 0;
        for col in first..=last {
            let Some(cell) = screen.history_cell(row, col) else {
                break;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            if cell.contents().is_empty() {
                spaces += 1;
                continue;
            }
            out.extend(std::iter::repeat_n(' ', spaces));
            spaces = 0;
            out.push_str(cell.contents());
        }
        if row < b.0 && !screen.history_wrapped(row) {
            out.push('\n')
        }
    }
    Some(out)
}
impl TerminalEngine {
    pub fn viewport(&self) -> Viewport {
        Viewport::new(self.parser.screen())
    }
    pub fn buffer_text(&self, span: Span) -> Option<String> {
        text(self.parser.screen(), span)
    }
    pub fn reveal(&mut self, span: Span) {
        let v = self.viewport();
        if v.alternate != span.alternate || span.start.0 < v.first {
            return;
        }
        let top = span.start.0.saturating_sub(u64::from(v.rows) / 2);
        self.parser
            .screen_mut()
            .set_scrollback(v.live.saturating_sub(top) as usize);
        self.generation = self.generation.wrapping_add(1);
    }
}

#[derive(Default, Debug)]
struct Line {
    text: String,
    cells: Vec<(usize, Position, Position)>,
}
impl Line {
    fn append(&mut self, s: &vt100::Screen, row: u64) {
        let mut occupied = self.cells.len();
        for col in 0..s.size().1 {
            let Some(c) = s.history_cell(row, col) else {
                break;
            };
            if c.is_wide_continuation() {
                continue;
            }
            self.cells.push((
                self.text.len(),
                (row, col),
                (row, col + u16::from(c.is_wide())),
            ));
            if c.contents().is_empty() {
                self.text.push(' ')
            } else {
                self.text.push_str(c.contents());
                occupied = self.cells.len();
            }
        }
        if let Some((len, ..)) = self.cells.get(occupied) {
            self.text.truncate(*len);
            self.cells.truncate(occupied)
        }
    }
    fn matches(&mut self, re: &regex::Regex, alt: bool, hits: &mut Vec<Span>) {
        for m in re.find_iter(&self.text).filter(|m| !m.is_empty()) {
            let start = self.cells.partition_point(|x| x.0 <= m.start()) - 1;
            let end = self.cells.partition_point(|x| x.0 < m.end()) - 1;
            hits.push(Span {
                start: self.cells[start].1,
                end: self.cells[end].2,
                alternate: alt,
            });
            if hits.len() >= MAX_HITS {
                break;
            }
        }
        self.text.clear();
        self.cells.clear();
    }
}
pub const MAX_HITS: usize = 50_000;
/// Copy small batches under the PTY lock. Run all regex work outside it.
pub fn search(
    engine: &std::sync::Weak<Mutex<TerminalEngine>>,
    query: &str,
    case: bool,
    regex: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Span>, String> {
    let pattern = if regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let re = regex::RegexBuilder::new(&pattern)
        .case_insensitive(!case)
        .size_limit(1 << 20)
        .build()
        .map_err(|_| "Invalid or complex regex".to_owned())?;
    let engine = engine.upgrade().ok_or("Closed")?;
    let v = engine.lock().map_err(|_| "Closed")?.viewport();
    let mut hits = vec![];
    let mut line = Line::default();
    let end = v.live + v.rows as u64;
    for row in v.first..end {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let wrapped = {
            let guard = engine.lock().map_err(|_| "Closed")?;
            if guard.viewport().alternate != v.alternate {
                return Err("Screen changed".into());
            }
            let s = guard.parser.screen();
            line.append(s, row);
            s.history_wrapped(row)
        };
        if !wrapped || row + 1 == end || line.text.len() > 65536 {
            line.matches(&re, v.alternate, &mut hits)
        }
        if hits.len() >= MAX_HITS {
            break;
        }
    }
    Ok(hits)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scroll_copy_and_eviction() {
        let mut p = vt100::Parser::new(3, 10, 3);
        p.process(b"one\r\ntwo\r\nthree\r\nfour");
        let v = Viewport::new(p.screen());
        let sel = v.span((1, 4), (0, 0));
        p.screen_mut().set_scrollback(1);
        assert_eq!(Viewport::new(p.screen()).clip(sel), Some(((1, 0), (2, 4))));
        assert_eq!(text(p.screen(), sel).unwrap(), "two\nthree");
        p.process(b"\r\nfive\r\nsix");
        assert_eq!(text(p.screen(), sel).unwrap(), "two\nthree");
        p.process(b"\r\nseven\r\neight");
        assert_eq!(text(p.screen(), sel), None);
    }
    #[test]
    fn wrapped_unicode() {
        let mut p = vt100::Parser::new(3, 5, 3);
        p.process("abc界dE".as_bytes());
        let mut line = Line::default();
        line.append(p.screen(), 0);
        line.append(p.screen(), 1);
        let mut hits = vec![];
        line.matches(&regex::Regex::new("界d.").unwrap(), false, &mut hits);
        assert_eq!(hits[0].start, (0, 3));
        assert_eq!(hits[0].end, (1, 1));
        assert_eq!(text(p.screen(), hits[0]).unwrap(), "界dE");
    }
}
