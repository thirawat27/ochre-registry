//! Drum Machine: eight sounds on sixteen steps, four patterns, and a song made of them. What is
//! made is kept in `/home/.drums`.
//!
//! `drums FILE.drums` opens a saved beat. From a terminal: `drums --wav FILE.wav [FILE.drums]`
//! writes the sound, `drums --example NUMBER FILE.wav` that of an example.

mod player;
mod song;
mod voices;

use std::sync::Arc;

use alovira::access::{AccessNode, Role};
use alovira::prelude::*;
use alovira::{FileDialog, Key, icons, kit};
use notepad::parts::{more, tool};

use player::{Order, Player};
use song::{EXAMPLES, LONGEST, MOST_SWING, MOST_VOLUME, PATTERNS, Pattern, STEPS, STRONG, Song, TEMPO, example, letter, wav};
use voices::{NAMES, VOICES};

const KEPT: &str = "/home/.drums";
/// How many changes can be taken back.
const BEFORE: usize = 100;

fn log(s: &str) {
    rt::log(&format!("drums: {s}"));
}

struct Drums {
    song: Arc<Song>,
    before: Vec<Arc<Song>>,
    /// The slider that changed something last. All its steps are undone at once.
    slid: Option<usize>,
    player: Player,
    /// The pattern that is shown.
    pattern: usize,
    copied: Option<Pattern>,
    /// Voice and step of the keys.
    cursor: Option<(usize, usize)>,
    /// What a drag over the steps writes.
    paint: Option<(u8, Arc<Song>)>,
    error: Option<(String, String)>,
}

fn load(path: &str) -> Result<Song, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    Song::parse(&text).ok_or_else(|| tr("This is not a beat of the Drum Machine.").into())
}

/// A rectangle that is smaller by so much on each side.
fn inset(r: Rect, x: f32, y: f32) -> Rect {
    rect(r.min.x + x, r.min.y + y, r.width() - 2.0 * x, r.height() - 2.0 * y)
}

impl Drums {
    fn new(file: Option<&String>) -> Self {
        let mut error = None;
        let mut song = load(KEPT).unwrap_or_default();
        if let Some(path) = file {
            match load(path) {
                Ok(s) => song = s,
                Err(e) => error = Some((tr("Cannot open the file").into(), format!("{path}\n{e}"))),
            }
        }
        let song = Arc::new(song);
        log("ready");
        Self { player: Player::new(song.clone()), song, before: Vec::new(), slid: None, pattern: 0, copied: None, cursor: None, paint: None, error }
    }

    fn set(&mut self, s: Song) {
        self.song = Arc::new(s);
        self.player.order(Order::Song(self.song.clone()));
    }

    fn remember(&mut self, old: Arc<Song>) {
        self.slid = None;
        if self.before.len() == BEFORE {
            self.before.remove(0);
        }
        self.before.push(old);
        self.keep();
    }

    /// Full disks do not stop the music, and saving under a name tells about them.
    fn keep(&self) {
        _ = std::fs::write(KEPT, self.song.to_text());
    }

    /// A change by a slider with a number of its own.
    fn slide(&mut self, slider: usize, how: impl FnOnce(&mut Song)) {
        if self.slid == Some(slider) {
            let mut s = (*self.song).clone();
            how(&mut s);
            self.set(s);
            self.keep();
        } else {
            self.change(how);
        }
        self.slid = Some(slider);
    }

    fn change(&mut self, how: impl FnOnce(&mut Song)) {
        let mut s = (*self.song).clone();
        how(&mut s);
        if s != *self.song {
            let old = self.song.clone();
            self.set(s);
            self.remember(old);
        }
    }

    fn undo(&mut self) {
        if let Some(s) = self.before.pop() {
            self.set((*s).clone());
            self.slid = None;
            self.keep();
        }
    }

    fn is_playing(&self) -> bool {
        self.player.at().is_some()
    }

    fn play(&mut self, whole: bool) {
        self.player.order(if self.is_playing() { Order::Stop } else { Order::Play(self.pattern, whole) });
    }

    fn show(&mut self, p: usize) {
        self.pattern = p;
        self.player.order(Order::Pattern(p));
    }

    fn keys(&mut self, ui: &mut Ui) {
        if !ui.ctx.has_keyboard() || self.error.is_some() {
            return;
        }
        if ui.ctx.input.take_shortcut('z') {
            self.undo();
        }
        if ui.ctx.input.take_shortcut('c') {
            self.copied = Some(self.song.patterns[self.pattern]);
        }
        if ui.ctx.input.take_shortcut('v')
            && let Some(p) = self.copied
        {
            let at = self.pattern;
            self.change(|s| s.patterns[at] = p);
        }
        if ui.ctx.input.take_shortcut('s') {
            self.ask_save(ui.ctx);
        }
        if ui.ctx.input.modifiers.command || ui.ctx.focus().is_some() {
            return;
        }
        if ui.ctx.input.take_key(Key::Space) {
            self.play(false);
        }
        for v in 0..VOICES {
            // The same keys on a Thai keyboard.
            let thai = ['ๅ', '/', '-', 'ภ', 'ถ', 'ุ', 'ึ', 'ค'][v];
            if ui.ctx.input.take_key(Key::Char(char::from(b'1' + v as u8))) || ui.ctx.input.take_key(Key::Char(thai)) {
                self.player.order(Order::Hit(v));
            }
        }
        for (key, dv, ds) in [(Key::Left, 0, -1), (Key::Right, 0, 1), (Key::Up, -1, 0), (Key::Down, 1, 0)] {
            if ui.ctx.input.take_key(key) {
                let (v, s) = self
                    .cursor
                    .map_or((0, 0), |(v, s)| ((v as i32 + dv).clamp(0, VOICES as i32 - 1) as usize, (s as i32 + ds).rem_euclid(STEPS as i32) as usize));
                self.cursor = Some((v, s));
            }
        }
        if let Some((v, s)) = self.cursor
            && ui.ctx.input.take_key(Key::Enter)
        {
            // Off, on, strong, and off again.
            let p = self.pattern;
            self.change(|x| x.patterns[p][v][s] = (x.patterns[p][v][s] + 1) % 3);
        }
    }

    fn ask_save(&self, ctx: &mut Context) {
        ctx.choose_files(FileDialog::save("save").title(tr("Save as…")).kind(tr("Beats"), &["drums"]).starts_in("/home").file_name("beat.drums"));
    }

    fn files(&mut self, ui: &mut Ui) {
        let mut first = |name: &str| ui.ctx.chosen_files(name).and_then(|f| f.into_iter().next()).map(|p| p.to_string_lossy().into_owned());
        let (open, save, sound) = (first("open"), first("save"), first("wav"));
        if let Some(path) = open.or_else(|| ui.ctx.input.files.first().map(|p| p.to_string_lossy().into_owned())) {
            match load(&path) {
                Ok(s) => self.change(|old| *old = s),
                Err(e) => self.error = Some((tr("Cannot open the file").into(), format!("{path}\n{e}"))),
            }
        }
        let data = [(save, false), (sound, true)];
        for (path, is_sound) in data.into_iter().filter_map(|(p, k)| Some((p?, k))) {
            let bytes = if is_sound { wav(&self.song, self.pattern, true) } else { self.song.to_text().into_bytes() };
            match std::fs::write(&path, bytes) {
                Ok(()) => {
                    log("saved");
                    ui.toast(format!("{} {path}", tr("Saved as")));
                }
                Err(e) => self.error = Some((tr("Cannot save").into(), format!("{path}\n{e}"))),
            }
        }
    }

    fn menu(&mut self, ui: &mut Ui) {
        more(ui, tr("More"), 230.0, |ui| {
            if ui.add(MenuItem::new(tr("Open…")).icon(icons::FOLDER_OPEN)).clicked {
                ui.ctx.choose_files(FileDialog::open("open").title(tr("Open…")).kind(tr("Beats"), &["drums"]).starts_in("/home"));
            }
            if ui.add(MenuItem::new(tr("Save as…")).icon(icons::SAVE).shortcut("Ctrl+S")).clicked {
                self.ask_save(ui.ctx);
            }
            if ui.add(MenuItem::new(tr("Save sound as WAV…")).icon(icons::SOUND_WAVE)).clicked {
                ui.ctx.choose_files(FileDialog::save("wav").title(tr("Save sound as WAV…")).kind("WAV", &["wav"]).starts_in("/home").file_name("beat.wav"));
            }
            ui.caption(tr("Fill the pattern with an example"));
            for (i, e) in EXAMPLES.iter().enumerate() {
                if ui.add(MenuItem::new(tr(e.0)).icon(icons::MUSIC)).clicked {
                    let p = self.pattern;
                    self.change(|s| {
                        s.patterns[p] = example(i);
                        (s.tempo, s.swing) = (e.1, e.2);
                    });
                }
            }
        });
    }

    /// The sounds with their steps.
    fn grid(&mut self, ui: &mut Ui, r: Rect) {
        let wide = r.width() >= 700.0;
        let names = if wide { 236.0 } else { (0.26 * r.width()).clamp(84.0, 120.0) };
        let steps = rect(r.min.x + names, r.min.y, r.width() - names, r.height());
        let (w, h) = (steps.width() / STEPS as f32, r.height() / VOICES as f32);
        let at = self.player.at().filter(|a| a.0 == self.pattern).map(|a| a.1);
        let theme = &ui.ctx.theme;
        let (accent, dark) = (theme.accent, theme.dark);
        let hit = ui.interact(ui.id().with("steps"), steps, Sense::Drag);
        let over = hit
            .pointer
            .filter(|_| hit.hovered || hit.held)
            .map(|p| vec2((p.x - steps.min.x) / w, (p.y - steps.min.y) / h))
            .filter(|p| p.x >= 0.0 && p.y >= 0.0);
        let over = over.map(|p| (p.y as usize, p.x as usize)).filter(|(v, s)| *v < VOICES && *s < STEPS);
        self.write(&hit, over);
        let s = ui.surface;
        for v in 0..VOICES {
            let y = r.min.y + h * v as f32;
            self.name(ui, rect(r.min.x, y, names - 8.0, h), v, wide);
            let muted = self.song.tracks[v].mute;
            for k in 0..STEPS {
                let place = inset(rect(steps.min.x + w * k as f32, y, w, h), (0.07 * w).clamp(1.5, 3.0), (0.09 * h).clamp(2.0, 4.0));
                let on = self.song.patterns[self.pattern][v][k];
                // The four beats can be told apart.
                let ground = s.text().alpha(if (k / 4) % 2 == 0 { 0.13 } else { 0.07 });
                let mut fill = match on {
                    0 => ground,
                    STRONG => accent,
                    _ => accent.alpha(0.55),
                };
                if muted && on > 0 {
                    fill = s.text().alpha(0.25);
                }
                let corners = Corners::Round((0.2 * place.width()).min(8.0));
                ui.painter().fill(place, corners, fill);
                if on == STRONG {
                    let mark = Rect::from_center_size(place.center(), Vec2::splat((0.22 * place.width()).clamp(4.0, 8.0)));
                    ui.painter().fill(mark, Corners::Round(0.5 * mark.width()), Color::WHITE.alpha(0.9));
                }
                if at == Some(k) {
                    ui.painter().fill(
                        place,
                        corners,
                        Color::WHITE.alpha(if on > 0 {
                            0.45
                        } else if dark {
                            0.12
                        } else {
                            0.5
                        }),
                    );
                }
                if over == Some((v, k)) {
                    ui.painter().stroke(place, corners, 1.0, s.text().alpha(0.35));
                }
                if self.cursor == Some((v, k)) {
                    ui.painter().stroke(place.expand(1.0), corners, 2.0, accent);
                }
                let id = ui.id().with(("step", v, k));
                ui.describe(|| AccessNode::new(id, Role::CheckBox, place, format!("{} {}", tr(NAMES[v]), k + 1)).selected(on > 0));
            }
        }
    }

    /// A press writes or clears a step, and a drag does the same to all others on its way.
    fn write(&mut self, hit: &Response, over: Option<(usize, usize)>) {
        let p = self.pattern;
        if let Some((v, k)) = over {
            if hit.secondary_clicked {
                self.change(|s| s.patterns[p][v][k] = if s.patterns[p][v][k] == STRONG { 1 } else { STRONG });
                return;
            }
            if hit.pressed {
                self.cursor = None;
                self.paint = Some((u8::from(self.song.patterns[p][v][k] == 0), self.song.clone()));
            }
            if let Some((to, _)) = self.paint.as_ref().filter(|_| hit.held || hit.pressed) {
                let was = self.song.patterns[p][v][k];
                if (was > 0) != (*to > 0) {
                    let mut s = (*self.song).clone();
                    s.patterns[p][v][k] = *to;
                    if *to > 0 && !self.is_playing() {
                        self.player.order(Order::Hit(v));
                    }
                    self.set(s);
                }
            }
        }
        if !hit.held
            && let Some((_, old)) = self.paint.take_if(|_| !hit.pressed)
            && old != self.song
        {
            self.remember(old);
        }
    }

    /// The name of a sound, which plays it, with its volume.
    fn name(&mut self, ui: &mut Ui, r: Rect, v: usize, wide: bool) {
        let id = ui.id().with(("name", v));
        let track = self.song.tracks[v];
        let left = inset(rect(r.min.x, r.min.y, if wide { 112.0 } else { r.width() - 26.0 }, r.height()), 0.0, 3.0);
        let hit = ui.interact(id, left, Sense::Press);
        let s = ui.surface;
        if hit.hovered {
            ui.painter().fill(left, Corners::Round(8.0), if hit.held { s.strong_fill() } else { s.fill() });
        }
        let style = if wide { ui.ctx.theme.body() } else { ui.ctx.theme.caption() }.weight(Weight::Semibold).max_lines(1);
        let l = ui.layout_text(tr(NAMES[v]), &style, Some(left.width() - 10.0));
        ui.painter().text(vec2(left.min.x + 8.0, left.center().y - 0.5 * l.size.y), &l, if track.mute { s.secondary() } else { s.text() });
        ui.describe(|| AccessNode::new(id, Role::Button, left, tr(NAMES[v])));
        if hit.tooltip(ui, &format!("{} ({})", tr("Listen"), v + 1)).pressed {
            self.player.order(Order::Hit(v));
        }
        let mute = Rect::from_center_size(vec2(left.max.x + 13.0, r.center().y), Vec2::splat(24.0));
        let icon = if track.mute { icons::SPEAKER_MUTE } else { icons::SPEAKER };
        let b = Button::icon_only(icon).plain().small().selected(track.mute).id("mute");
        if ui.at(id.with("mute"), mute, |ui| ui.add(b).tooltip(ui, tr("Mute")).clicked).inner {
            self.change(|s| s.tracks[v].mute = !track.mute);
        }
        if wide {
            let place = Rect::from_min_max(vec2(mute.max.x + 6.0, r.center().y - 14.0), vec2(r.max.x - 6.0, r.center().y + 14.0));
            let mut volume = f32::from(track.volume);
            ui.at(id.with("volume"), place, |ui| {
                let slider = Slider::new(tr("Volume"), &mut volume, 0.0..=f32::from(MOST_VOLUME)).step(1.0).width(place.width());
                ui.add(slider);
            });
            if volume as u8 != track.volume {
                self.slide(v, |s| s.tracks[v].volume = volume as u8);
            }
        }
    }

    fn below(&mut self, ui: &mut Ui, narrow: bool) {
        ui.spacing = 10.0;
        let mut p = self.pattern;
        ui.row(|ui| {
            if !narrow {
                ui.strong(tr("Pattern"));
            }
            ui.add(Segmented::new(&mut p, &["A", "B", "C", "D"]).width(if narrow { 150.0 } else { 190.0 }));
            if tool(ui, icons::COPY, tr("Copy the pattern (Ctrl+C)")) {
                self.copied = Some(self.song.patterns[self.pattern]);
                ui.toast(tr("Copied. Choose another pattern and paste."));
            }
            if ui.enabled(self.copied.is_some(), |ui| tool(ui, icons::CLIPBOARD, tr("Paste (Ctrl+V)")))
                && let Some(c) = self.copied
            {
                let at = self.pattern;
                self.change(|s| s.patterns[at] = c);
            }
            if tool(ui, icons::ERASER, tr("Clear the pattern")) {
                let at = self.pattern;
                self.change(|s| s.patterns[at] = [[0; STEPS]; VOICES]);
            }
            if !narrow {
                self.speed(ui, 130.0);
            }
        });
        if p != self.pattern {
            self.show(p);
        }
        if narrow {
            ui.row(|ui| self.speed(ui, 0.5 * ui.available_width() - 80.0));
        }
        self.order(ui);
    }

    fn speed(&mut self, ui: &mut Ui, width: f32) {
        let (mut tempo, mut swing) = (self.song.tempo as f32, self.song.swing as f32);
        ui.caption(format!("{} {}", tr("Tempo"), self.song.tempo));
        ui.add(Slider::new(tr("Tempo"), &mut tempo, TEMPO.0 as f32..=TEMPO.1 as f32).step(1.0).width(width.max(50.0)));
        ui.caption(format!("{} {}%", tr("Swing"), self.song.swing));
        ui.add(Slider::new(tr("Swing"), &mut swing, 0.0..=MOST_SWING as f32).step(1.0).width((0.6 * width).max(50.0)));
        if tempo as u32 != self.song.tempo {
            self.slide(VOICES, |s| s.tempo = tempo as u32);
        }
        if swing as u32 != self.song.swing {
            self.slide(VOICES + 1, |s| s.swing = swing as u32);
        }
    }

    /// The patterns of the song in their order.
    fn order(&mut self, ui: &mut Ui) {
        let mut remove = None;
        let mut add = None;
        ui.row(|ui| {
            ui.spacing = 6.0;
            ui.strong(tr("Song"));
            for p in 0..PATTERNS {
                let b = Button::new(format!("+ {}", letter(p))).small().id(("add", p));
                if ui.add(b).tooltip(ui, tr("Add this pattern to the end of the song")).clicked {
                    add = Some(p as u8);
                }
            }
            let on = !self.song.order.is_empty();
            let label = if self.is_playing() { tr("Stop") } else { tr("Play the song") };
            if ui.enabled(on, |ui| ui.add(Button::new(label).small().id("song")).clicked) {
                self.play(true);
            }
        });
        let r = ui.allocate(vec2(ui.available_width(), 34.0));
        let s = ui.surface;
        ui.painter().fill(r, Corners::Round(10.0), s.fill());
        if self.song.order.is_empty() {
            let l = ui.layout_text(
                tr("Add patterns to put a song together. Without one, the pattern repeats."),
                &ui.ctx.theme.caption().max_lines(1),
                Some(r.width() - 20.0),
            );
            ui.painter().text(vec2(r.min.x + 10.0, r.center().y - 0.5 * l.size.y), &l, s.secondary());
        }
        let count = self.song.order.len();
        let wide = ((r.width() - 12.0) / count.max(1) as f32).min(34.0);
        let accent = ui.ctx.theme.accent;
        for (i, &p) in self.song.order.iter().enumerate() {
            let place = rect(r.min.x + 6.0 + wide * i as f32, r.min.y + 5.0, wide - 2.0, 24.0);
            let hit = ui.interact(ui.id().with(("part", i)), place, Sense::Click);
            ui.painter().fill(place, Corners::Round(6.0), accent.alpha(if hit.hovered { 0.5 } else { 0.18 + 0.09 * f32::from(p) }));
            if wide > 12.0 {
                let l = ui.layout_text(&letter(usize::from(p)).to_string(), &ui.ctx.theme.caption().weight(Weight::Bold), None);
                ui.painter().text_centered(place, &l, s.text(), 1.0);
            }
            if hit.tooltip(ui, tr("Click to take it out")).clicked {
                remove = Some(i);
            }
        }
        if let Some(p) = add.filter(|_| count < LONGEST) {
            self.change(|s| s.order.push(p));
        }
        if let Some(i) = remove {
            self.change(|s| _ = s.order.remove(i));
        }
    }
}

impl Program for Drums {
    fn header(&mut self, ui: &mut Ui) {
        self.keys(ui);
        ui.row_right(|ui| {
            let (icon, name) = if self.is_playing() { (icons::STOP, tr("Stop")) } else { (Icon::Play, tr("Play")) };
            if ui.add(Button::new(name).icon(icon).prominent().id("play")).tooltip(ui, tr("Space")).clicked {
                self.play(false);
            }
            if ui.enabled(!self.before.is_empty(), |ui| tool(ui, icons::UNDO, tr("Undo (Ctrl+Z)"))) {
                self.undo();
            }
            self.menu(ui);
        });
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.files(ui);
        let narrow = ui.ctx.screen().width() < 760.0;
        let all = ui.available().shrink(if kit::is_narrow(ui) { 12.0 } else { 18.0 });
        let below = if narrow { 164.0 } else { 122.0 };
        let mut grid = Rect::from_min_max(all.min, vec2(all.max.x, all.max.y - below - 12.0));
        if self.player.is_silent() {
            let head = ui.at(ui.id().with("silent"), all, |ui| Banner::warning(tr("The sound card does not play anything.")).show(ui));
            grid.min.y = head.rect.max.y + 8.0;
        }
        self.grid(ui, grid);
        ui.at(ui.id().with("below"), rect(all.min.x, all.max.y - below, all.width(), below), |ui| self.below(ui, narrow));
        if let Some((title, text)) = &self.error {
            let mut open = true;
            if ui.alert(&mut open, title, text, &[tr("OK")]).is_some() || !open {
                self.error = None;
            }
        }
    }
}

/// Answers a command in the terminal, and writes the same to the log.
fn command(args: &[String]) -> i32 {
    match answer(args) {
        Some(Ok(s)) => {
            println!("drums: {s}");
            log(&s);
            0
        }
        Some(Err(s)) => {
            println!("drums: refused: {s}");
            log(&format!("refused: {s}"));
            1
        }
        None => {
            println!("usage: drums [FILE.drums | --wav FILE.wav [FILE.drums] | --example NUMBER FILE.wav]");
            2
        }
    }
}

fn answer(args: &[String]) -> Option<Result<String, String>> {
    let (song, to) = match args {
        [k, to] if k == "--wav" => (Ok(load(KEPT).unwrap_or_default()), to),
        [k, to, from] if k == "--wav" => (load(from), to),
        [k, n, to] if k == "--example" => {
            let n = n.parse::<usize>().ok().filter(|n| (1..=EXAMPLES.len()).contains(n));
            let song = n.map(|n| {
                let mut s = Song { tempo: EXAMPLES[n - 1].1, swing: EXAMPLES[n - 1].2, ..Song::default() };
                s.patterns[0] = example(n - 1);
                s
            });
            (song.ok_or_else(|| format!("the examples are 1 to {}", EXAMPLES.len())), to)
        }
        _ => return None,
    };
    Some(song.and_then(|s| {
        let bytes = wav(&s, 0, true);
        std::fs::write(to, &bytes).map_err(|e| e.to_string())?;
        let samples = (bytes.len() - 44) / 2;
        Ok(format!("wrote {:.1} seconds of sound", samples as f32 / voices::RATE as f32))
    }))
}

pub fn main() {
    alovira::add_words(include_str!("th.txt"));
    let args = rt::args();
    if args.first().is_some_and(|a| a.starts_with("--")) {
        std::process::exit(command(&args));
    }
    App::new(tr("Drum Machine")).size(900.0, 560.0).run_program(Drums::new(args.first()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_is_undone_at_once() {
        let mut d = Drums::new(None);
        d.set(Song::default());
        (60..90).for_each(|t| d.slide(VOICES, |s| s.tempo = t));
        d.slide(0, |s| s.tracks[0].volume = 3);
        assert_eq!((d.song.tempo, d.before.len()), (89, 2));
        d.undo();
        assert_eq!((d.song.tempo, d.song.tracks[0].volume), (89, 8));
        d.undo();
        assert_eq!(*d.song, Song::default());
        d.slide(VOICES, |s| s.tempo = 61);
        assert_eq!(d.before.len(), 1, "a new change after undoing");
    }

    fn ask(line: &str) -> Option<Result<String, String>> {
        answer(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn the_lines_that_the_tests_of_the_system_wait_for() {
        let path = std::env::temp_dir().join(format!("drums-test-{}.wav", std::process::id()));
        // 112 beats a minute: 32 steps are 4.3 seconds, and the last sound fades.
        let said = answer(&["--example".into(), "1".into(), path.to_string_lossy().into_owned()]);
        assert!(matches!(&said, Some(Ok(s)) if s.starts_with("wrote 4.") && s.ends_with(" seconds of sound")), "{said:?}");
        std::fs::remove_file(&path).expect("removed");
        assert_eq!(ask("--example 9 x.wav"), Some(Err("the examples are 1 to 5".into())));
        assert!(matches!(ask("--wav x.wav /no/such.drums"), Some(Err(_))));
        assert_eq!([ask(""), ask("--wav"), ask("--what x")], [None, None, None]);
    }
}
