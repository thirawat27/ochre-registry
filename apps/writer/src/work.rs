//! A document that is being written: the caret, what is selected, and the way back.

use crate::doc::{COLUMNS, Doc, Kind, LEVELS, List, Look, Pos, Set, pos};
use notepad::words::{self, Dictionary};

/// Most steps that can be undone.
const STEPS: usize = 300;
/// Typing that goes on within this many seconds is one step.
const PAUSE: f64 = 1.5;

/// What a change does. Those of the same kind that follow each other are undone together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    Types,
    Deletes,
    Other,
}

#[derive(Clone)]
struct Step {
    doc: Doc,
    caret: Pos,
    anchor: Pos,
    version: u64,
}

pub struct Work {
    pub doc: Doc,
    pub caret: Pos,
    /// The other end of what is selected.
    pub anchor: Pos,
    /// The look for what is typed next, when it is not the one of the letters before.
    pub next: Option<Look>,
    past: Vec<Step>,
    future: Vec<Step>,
    last: Option<(Does, Pos, f64)>,
    version: u64,
    versions: u64,
    saved: u64,
}

impl Work {
    pub fn new(doc: Doc) -> Self {
        let start = Pos::default();
        Self { doc, caret: start, anchor: start, next: None, past: Vec::new(), future: Vec::new(), last: None, version: 0, versions: 0, saved: 0 }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn is_modified(&self) -> bool {
        self.version != self.saved
    }

    pub fn mark_saved(&mut self) {
        (self.saved, self.last) = (self.version, None);
    }

    pub fn mark_unsaved(&mut self) {
        self.saved = u64::MAX;
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    fn step(&self) -> Step {
        Step { doc: self.doc.clone(), caret: self.caret, anchor: self.anchor, version: self.version }
    }

    pub fn change(&mut self, does: Does, now: f64, f: impl FnOnce(&mut Self)) {
        let goes_on = does != Does::Other && self.caret == self.anchor && self.last.is_some_and(|l| l.0 == does && l.1 == self.caret && now - l.2 < PAUSE);
        if !goes_on {
            self.past.push(self.step());
            if self.past.len() > STEPS {
                self.past.remove(0);
            }
        }
        self.future.clear();
        f(self);
        self.versions += 1;
        self.version = self.versions;
        self.caret = self.doc.valid(self.caret);
        self.anchor = self.doc.valid(self.anchor);
        self.last = Some((does, self.caret, now));
    }

    /// Goes a step back, or forward again.
    pub fn undo(&mut self, forward: bool) -> bool {
        let Some(to) = (if forward { &mut self.future } else { &mut self.past }).pop() else { return false };
        let now = self.step();
        if forward { &mut self.past } else { &mut self.future }.push(now);
        (self.doc, self.caret, self.anchor, self.version) = (to.doc, to.caret, to.anchor, to.version);
        (self.last, self.next) = (None, None);
        true
    }

    // ---- The caret ----

    pub fn selection(&self) -> (Pos, Pos) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn go(&mut self, to: Pos, extend: bool) {
        self.caret = self.doc.valid(to);
        if !extend {
            self.anchor = self.caret;
        }
        (self.next, self.last) = (None, None);
    }

    pub fn before(&self, p: Pos, word: bool) -> Pos {
        if p.at == 0 {
            return if p.para == 0 { p } else { pos(p.para - 1, self.doc.para(p.para - 1).len()) };
        }
        let text = &self.doc.para(p.para).text;
        pos(p.para, if word { words::last_word(text, p.at, Dictionary::system()) } else { words::before(text, p.at) })
    }

    pub fn after(&self, p: Pos, word: bool) -> Pos {
        let text = &self.doc.para(p.para).text;
        if p.at >= text.len() {
            return if p.para + 1 < self.doc.paras.len() { pos(p.para + 1, 0) } else { p };
        }
        pos(p.para, if word { words::next_word(text, p.at, Dictionary::system()) } else { words::after(text, p.at) })
    }

    pub fn select_word(&mut self, p: Pos) {
        let (a, z) = words::around(&self.doc.para(p.para).text, p.at, Dictionary::system());
        (self.anchor, self.caret, self.next, self.last) = (pos(p.para, a), pos(p.para, z), None, None);
    }

    /// The look of what is selected, or of what is typed next.
    pub fn look(&self) -> Look {
        let (from, to) = self.selection();
        if from == to {
            return self.next.unwrap_or_else(|| self.doc.look_at(from));
        }
        self.doc.parts(from, to).find(|(_, r)| !r.is_empty()).map_or_else(|| self.doc.look_at(from), |(i, r)| self.doc.para(i).look_at(r.start + 1))
    }

    // ---- Writing ----

    fn cut_out(&mut self) {
        let (from, to) = self.selection();
        self.caret = self.doc.delete(from, to);
        self.anchor = self.caret;
    }

    pub fn write(&mut self, text: &str, now: f64) {
        let look = self.look();
        let does = if self.has_selection() || text.contains('\n') { Does::Other } else { Does::Types };
        self.change(does, now, |w| {
            w.cut_out();
            w.caret = w.doc.insert(w.caret, text, look);
            w.anchor = w.caret;
        });
        self.next = None;
        if text == " " {
            self.start_list(now);
        }
    }

    /// A line that begins with `- ` or `1. ` becomes a list. Undo gives the signs back.
    fn start_list(&mut self, now: f64) {
        let p = self.doc.para(self.caret.para);
        if p.set.list != List::None || p.set.kind != Kind::Body {
            return;
        }
        let list = match &p.text[..self.caret.at] {
            "- " | "* " | "• " => List::Bullets,
            "1. " | "1) " => List::Numbers,
            _ => return,
        };
        self.change(Does::Other, now, |w| {
            let from = pos(w.caret.para, 0);
            w.caret = w.doc.delete(from, w.caret);
            w.anchor = w.caret;
            w.doc.edit(w.caret.para).set.list = list;
        });
    }

    pub fn enter(&mut self, now: f64) {
        let p = self.doc.para(self.caret.para);
        // Enter in an empty point of a list ends the list.
        if !self.has_selection() && p.text.is_empty() && p.set.list != List::None {
            return self.change(Does::Other, now, |w| {
                let set = &mut w.doc.edit(w.caret.para).set;
                if set.level > 0 { set.level -= 1 } else { set.list = List::None }
            });
        }
        let look = self.look();
        self.change(Does::Types, now, |w| {
            w.cut_out();
            // Before a table at the start of the document nothing could be written otherwise.
            if w.caret == Pos::default() && w.doc.para(0).cell.is_some() {
                w.doc.paras.insert(0, std::sync::Arc::new(crate::doc::Para::new("", Look::PLAIN, Set::default())));
                return;
            }
            w.caret = w.doc.split(w.caret);
            w.anchor = w.caret;
        });
        let p = self.doc.para(self.caret.para);
        self.next = (p.text.is_empty() && p.set.kind == self.doc.para(self.caret.para - usize::from(self.caret.para > 0)).set.kind).then_some(look);
        self.last = self.last.map(|l| (l.0, self.caret, l.2));
    }

    pub fn delete(&mut self, back: bool, word: bool, now: f64) {
        if self.has_selection() {
            return self.change(Does::Other, now, Self::cut_out);
        }
        let p = self.doc.para(self.caret.para);
        if back && self.caret.at == 0 && (p.set.list != List::None || p.set.level > 0 || p.set.breaks) {
            return self.change(Does::Other, now, |w| {
                let set = &mut w.doc.edit(w.caret.para).set;
                match () {
                    () if set.list != List::None => set.list = List::None,
                    () if set.level > 0 => set.level -= 1,
                    () => set.breaks = false,
                }
            });
        }
        let to = if back { self.before(self.caret, word) } else { self.after(self.caret, word) };
        if to == self.caret {
            return;
        }
        let (from, end) = (to.min(self.caret), to.max(self.caret));
        if from.para != end.para {
            let (a, b) = (self.doc.para(from.para), self.doc.para(end.para));
            // Cells do not join.
            if a.cell != b.cell {
                return self.go(to, false);
            }
            // A picture is selected first, so nobody deletes it unseen.
            let picture = if back { from.para } else { end.para };
            let own = if back { end.para } else { from.para };
            if self.doc.para(picture).picture.is_some() {
                let empty = self.doc.para(own).text.is_empty();
                if empty {
                    self.change(Does::Other, now, |w| _ = w.doc.paras.remove(own));
                }
                let i = if empty && own < picture { picture - 1 } else { picture };
                (self.anchor, self.caret, self.last) = (pos(i, 0), pos(i, self.doc.para(i).len()), None);
                return;
            }
        }
        self.change(Does::Deletes, now, |w| {
            w.caret = w.doc.delete(from, end);
            w.anchor = w.caret;
        });
    }

    /// Tab: the next cell, a step to the right, or the sign itself.
    pub fn tab(&mut self, back: bool, now: f64) {
        let (from, to) = self.selection();
        let p = self.doc.para(self.caret.para);
        if let Some(c) = p.cell {
            let r = self.doc.table_range(self.caret.para);
            let next = if back {
                (r.start..self.caret.para).rev().find(|i| self.doc.para(*i).cell != Some(c))
            } else {
                (self.caret.para..r.end).find(|i| self.doc.para(*i).cell != Some(c))
            };
            match next {
                Some(i) => {
                    // To the start of that cell, with all of it selected.
                    let own = self.doc.para(i).cell;
                    let start = (r.start..=i).find(|k| self.doc.para(*k).cell == own).unwrap_or(i);
                    let end = (start..r.end).take_while(|k| self.doc.para(*k).cell == own).last().unwrap_or(i);
                    self.go(pos(start, 0), false);
                    self.go(pos(end, self.doc.para(end).len()), true);
                }
                None if !back => self.change(Does::Other, now, |w| {
                    if w.doc.grow_table(w.caret.para, true, true) {
                        let i = w.doc.cell_start(w.caret.para, c.row + 1, 0).unwrap_or(w.caret.para);
                        (w.caret, w.anchor) = (pos(i, 0), pos(i, 0));
                    }
                }),
                None => {}
            }
            return;
        }
        if back || from.para != to.para || p.set.list != List::None && from.at == 0 || p.set.list != List::None && p.text.is_empty() {
            self.shift(!back, now);
        } else {
            self.write("\t", now);
        }
    }

    /// Moves the selected paragraphs to the right, or back.
    pub fn shift(&mut self, right: bool, now: f64) {
        self.arrange(now, &|s| s.level = if right { (s.level + 1).min(LEVELS) } else { s.level.saturating_sub(1) });
    }

    pub fn arrange(&mut self, now: f64, f: &dyn Fn(&mut Set)) {
        let (from, to) = self.selection();
        // Up to the start of a line does not mean that line.
        let last = if to.at == 0 && to.para > from.para { to.para - 1 } else { to.para };
        self.change(Does::Other, now, |w| w.doc.arrange(from.para, last, f));
    }

    pub fn restyle(&mut self, now: f64, f: &dyn Fn(&mut Look)) {
        let (from, to) = self.selection();
        if from == to {
            let mut look = self.look();
            f(&mut look);
            self.next = Some(look);
            if self.doc.para(from.para).text.is_empty() {
                self.change(Does::Other, now, |w| w.doc.restyle(from, to, f));
            }
            return;
        }
        self.change(Does::Other, now, |w| w.doc.restyle(from, to, f));
    }

    pub fn copied(&self) -> Doc {
        let (from, to) = self.selection();
        self.doc.copy(from, to)
    }

    pub fn paste(&mut self, from: &Doc, now: f64) {
        self.change(Does::Other, now, |w| {
            w.cut_out();
            w.caret = w.doc.paste(w.caret, from);
            w.anchor = w.caret;
        });
    }

    pub fn put_table(&mut self, rows: u16, cols: u16, now: f64) -> bool {
        if self.doc.para(self.caret.para).cell.is_some() || cols > COLUMNS {
            return false;
        }
        self.change(Does::Other, now, |w| {
            w.cut_out();
            w.caret = w.doc.put_table(w.caret, rows, cols).unwrap_or(w.caret);
            w.anchor = w.caret;
        });
        true
    }

    pub fn replace_all(&mut self, what: &str, new: &str, now: f64) -> usize {
        let all = self.doc.find(what);
        if all.is_empty() {
            return 0;
        }
        self.change(Does::Other, now, |w| {
            for (i, r) in all.iter().rev() {
                let look = w.doc.para(*i).look_at(r.start + 1);
                w.doc.edit(*i).replace(r.clone(), new, look);
            }
            w.anchor = w.caret;
        });
        all.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(text: &str) -> Work {
        Work::new(Doc::of_text(text))
    }

    fn text(w: &Work) -> String {
        assert!(w.doc.is_whole());
        w.doc.text(pos(0, 0), w.doc.end())
    }

    #[test]
    fn typing_is_undone_together() {
        let mut w = work("");
        for (i, c) in ["a", "b", "c"].iter().enumerate() {
            w.write(c, 0.1 * i as f64);
        }
        w.write("d", 10.0);
        w.enter(10.1);
        w.write("e", 10.2);
        assert_eq!(text(&w), "abcd\ne");
        assert!(w.undo(false));
        assert_eq!(text(&w), "abc");
        assert!(w.undo(false) && !w.undo(false) && !w.is_modified());
        assert!(w.undo(true) && w.undo(true) && !w.undo(true));
        assert_eq!((text(&w).as_str(), w.caret), ("abcd\ne", pos(1, 1)));
    }

    #[test]
    fn a_look_goes_on_while_typing() {
        let mut w = work("");
        w.restyle(0.0, &|l| l.bold = true);
        w.write("x", 0.1);
        w.enter(0.2);
        w.write("y", 0.3);
        assert!(w.doc.para(0).look_at(1).bold && w.doc.para(1).look_at(1).bold);
        w.restyle(0.4, &|l| l.bold = false);
        w.write("z", 0.5);
        assert!(!w.look().bold && w.doc.para(1).looks.len() == 2);
        // Not after a heading.
        let mut w = work("head");
        w.go(pos(0, 4), false);
        w.arrange(0.0, &|s| s.kind = Kind::One);
        w.enter(1.0);
        assert_eq!((w.next, w.doc.para(1).set.kind), (None, Kind::Body));
    }

    #[test]
    fn lists_begin_and_end() {
        let mut w = work("");
        w.write("-", 0.0);
        w.write(" ", 0.1);
        assert_eq!((text(&w).as_str(), w.doc.para(0).set.list), ("", List::Bullets));
        w.write("one", 0.2);
        w.enter(0.3);
        assert_eq!(w.doc.para(1).set.list, List::Bullets);
        w.tab(false, 0.4);
        assert_eq!(w.doc.para(1).set.level, 1);
        w.enter(0.5);
        w.enter(0.6);
        assert_eq!((w.doc.para(1).set, w.doc.paras.len()), (Set::default(), 2));
        w.go(pos(0, 0), false);
        w.delete(true, false, 1.0);
        assert_eq!(w.doc.para(0).set.list, List::None);
    }

    #[test]
    fn cells_are_reached_with_tab() {
        let mut w = work("a");
        w.go(pos(0, 1), false);
        assert!(w.put_table(1, 2, 0.0) && !w.put_table(1, 1, 0.0));
        w.write("x", 0.0);
        w.tab(false, 0.0);
        w.write("y", 0.0);
        w.tab(false, 0.0);
        w.write("z", 0.0);
        assert_eq!(text(&w), "a\nx\ty\nz\t\n");
        w.tab(true, 0.0);
        assert_eq!(w.selection(), (pos(2, 0), pos(2, 1)));
        // Backspace does not join cells.
        w.go(pos(2, 0), false);
        w.delete(true, false, 0.0);
        assert_eq!((text(&w).as_str(), w.caret), ("a\nx\ty\nz\t\n", pos(1, 1)));
    }

    #[test]
    fn everything_found_is_replaced() {
        let mut w = work("one ONE\nnone");
        assert_eq!((w.replace_all("one", "1", 0.0), text(&w)), (3, "1 1\nn1".into()));
        assert_eq!(w.replace_all("zzz", "1", 0.0), 0);
        assert!(w.undo(false));
        assert_eq!(text(&w), "one ONE\nnone");
    }
}
