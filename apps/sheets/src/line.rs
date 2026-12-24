//! The line in which a cell is written: in the cell itself and in the title bar.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use alovira::prelude::*;
use alovira::text::TextLayout;
use notepad::words::{self, Dictionary};

/// Seconds that the caret is seen, and until it is seen again.
const BLINK: (f64, f64) = (0.56, 1.06);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub text: String,
    pub caret: usize,
    /// The other end of what is selected.
    pub anchor: usize,
}

impl Line {
    pub fn new(text: String) -> Self {
        let end = text.len();
        Self { text, caret: end, anchor: end }
    }

    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn go(&mut self, to: usize, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
    }

    pub fn insert(&mut self, new: &str) {
        self.replace(self.selection(), new);
    }

    pub fn replace(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        self.go(range.start + new.len(), false);
    }

    pub fn before(&self, word: bool) -> usize {
        if word { words::last_word(&self.text, self.caret, Dictionary::system()) } else { words::before(&self.text, self.caret) }
    }

    pub fn after(&self, word: bool) -> usize {
        if word { words::next_word(&self.text, self.caret, Dictionary::system()) } else { words::after(&self.text, self.caret) }
    }

    pub fn delete(&mut self, back: bool, word: bool) {
        if self.caret == self.anchor {
            self.anchor = if back { self.before(word) } else { self.after(word) };
        }
        self.insert("");
    }

    /// The letters right before the caret that may be the start of the name of a function.
    pub fn name(&self) -> Option<Range<usize>> {
        let head = &self.text[..self.caret];
        if self.caret != self.anchor || !head.starts_with('=') || head.matches('"').count() % 2 == 1 {
            return None;
        }
        let start = head.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '.' || c == '$').len();
        let next = self.text[self.caret..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '(');
        (start < self.caret
            && head[start..].starts_with(|c: char| c.is_ascii_alphabetic())
            && !next
            && !head[..start].ends_with(|c: char| c.is_alphanumeric() || c == '!'))
        .then_some(start..self.caret)
    }
}

/// How a line is drawn.
pub struct Look<'a> {
    pub style: TextStyle,
    pub ink: Color,
    /// Parts in another color.
    pub spans: &'a [Span],
    /// Since when the caret stands where it is. Without it there is none.
    pub since: Option<f64>,
}

impl Look<'_> {
    pub fn layout(&self, ui: &mut Ui, line: &Line) -> Arc<TextLayout> {
        // Each end of a line is one byte, and so is a space.
        ui.layout_marked(&line.text.replace(['\n', '\r', '\t'], " "), self.spans, &self.style, None)
    }

    /// Draws the line in the middle of an area. `scroll` moves so that the caret is seen.
    pub fn draw(&self, ui: &mut Ui, area: Rect, line: &Line, scroll: &mut f32) {
        let layout = self.layout(ui, line);
        let caret = layout.caret(line.caret);
        if self.since.is_some() {
            *scroll = scroll.clamp((caret.min.x - area.width() + 2.0).max(0.0), caret.min.x.max(0.0));
            *scroll = scroll.min((layout.size.x - area.width() + 2.0).max(0.0));
        } else {
            *scroll = 0.0;
        }
        let at = vec2(area.min.x - *scroll, area.center().y - 0.5 * layout.size.y);
        let accent = ui.ctx.theme.accent;
        let clip = area.expand2(vec2(2.0, 0.0)).intersect(ui.clip());
        if self.since.is_some() && line.caret != line.anchor {
            for r in layout.selection(line.selection().start, line.selection().end) {
                ui.painter().clipped(clip).fill(r.translate(at), Corners::Round(2.0), accent.alpha(0.32));
            }
        }
        ui.painter().clipped(clip).text(at, &layout, self.ink);
        let Some(since) = self.since.filter(|_| ui.ctx.input.focused) else { return };
        let t = (ui.ctx.time() - since).rem_euclid(BLINK.1);
        let caret = caret.translate(at);
        if t < BLINK.0 {
            ui.painter().clipped(clip).fill(rect(caret.min.x - 1.0, caret.min.y, 2.0, caret.height()), Corners::Round(1.0), accent);
        }
        let next = if t < BLINK.0 { BLINK.0 - t } else { BLINK.1 - t };
        ui.ctx.request_repaint_after(Duration::from_secs_f64(next.max(0.001)));
        ui.ctx.set_text_caret(rect(caret.min.x, caret.min.y, 1.0, caret.height()));
    }

    /// The place in the text under a point.
    pub fn at(&self, ui: &mut Ui, area: Rect, line: &Line, scroll: f32, x: f32) -> usize {
        let layout = self.layout(ui, line);
        layout.index_at(vec2(x - area.min.x + scroll, 0.5 * layout.size.y)).min(line.text.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_edited() {
        let mut l = Line::new("กี่ไร 12".into());
        l.delete(true, false);
        assert_eq!(l.text, "กี่ไร 1");
        l.go(0, false);
        l.go(l.after(false), true);
        assert_eq!(l.selected(), "กี่", "a letter goes with its marks");
        l.insert("x");
        assert_eq!((l.text.as_str(), l.caret), ("xไร 1", 1));
        l.delete(false, true);
        assert!(l.text.starts_with('x') && l.text.len() < "xไร 1".len());
    }

    #[test]
    fn names_of_functions_are_seen() {
        let name = |t: &str| Line::new(t.into()).name().map(|r| t[r].to_owned());
        assert_eq!((name("=su"), name("=1+Ave"), name("=SUM(A1,ma")), (Some("su".into()), Some("Ave".into()), Some("ma".into())));
        assert_eq!((name("su"), name("=\"su"), name("=1"), name("="), name("=กsu"), name("=One!A")), (None, None, None, None, None, None));
    }
}
