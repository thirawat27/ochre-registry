//! How a card looks. The size is that of the place it lies in.

use alovira::prelude::*;
use alovira::{Outline, icons};

use crate::game::{Card, RANKS, is_red, rank, suit};
use crate::table;

/// Taller and narrower than the one of the system, as on a card.
const DIAMOND: Icon = Icon::solid("Diamonds", "M12 2.6Q15.6 7.8 19.4 12Q15.6 16.2 12 21.4Q8.4 16.2 4.6 12Q8.4 7.8 12 2.6Z");
pub const SUITS: [Icon; 4] = [icons::SPADE_SOLID, icons::HEART, icons::CLUB_SOLID, DIAMOND];

/// Height of a card for a width of 1.
pub const TALL: f32 = 1.42;

pub fn corners(r: Rect) -> Corners {
    Corners::Round(0.085 * r.height() / TALL)
}

pub fn ink(theme: &Theme, c: Card) -> Color {
    match (is_red(c), theme.dark) {
        (true, false) => Color::hex(0xc8283c),
        (true, true) => Color::hex(0xff7683),
        (false, false) => Color::hex(0x23232a),
        (false, true) => Color::hex(0xe9e9f0),
    }
}

/// Where the signs of a number card are, from the middle, in parts of the width and height.
fn signs(rank: u8) -> &'static [(f32, f32)] {
    const L: f32 = -0.2;
    const R: f32 = 0.2;
    const ALL: [&[(f32, f32)]; 10] = [
        &[(0.0, 0.0)],
        &[(0.0, -0.3), (0.0, 0.3)],
        &[(0.0, -0.3), (0.0, 0.0), (0.0, 0.3)],
        &[(L, -0.3), (R, -0.3), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (0.0, 0.0), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (L, 0.0), (R, 0.0), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (0.0, -0.15), (L, 0.0), (R, 0.0), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (0.0, -0.15), (L, 0.0), (R, 0.0), (0.0, 0.15), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (L, -0.1), (R, -0.1), (0.0, 0.0), (L, 0.1), (R, 0.1), (L, 0.3), (R, 0.3)],
        &[(L, -0.3), (R, -0.3), (0.0, -0.2), (L, -0.1), (R, -0.1), (L, 0.1), (R, 0.1), (0.0, 0.2), (L, 0.3), (R, 0.3)],
    ];
    ALL[usize::from(rank)]
}

/// Draws a card. `turned` goes from 0, its back, to 1, its face. `covered` ones lie under another
/// card, so that only their corner is seen.
pub fn draw(ui: &mut Ui, r: Rect, c: Card, turned: f32, covered: bool, lifted: bool) {
    let across = (2.0 * turned - 1.0).abs().max(0.06);
    let shape = Rect::from_center_size(r.center(), vec2(r.width() * across, r.height()));
    let corners = corners(r);
    let theme = &ui.ctx.theme;
    let (paper, dark) = (table::paper(theme), theme.dark);
    let edge = if dark { Color::WHITE.alpha(0.16) } else { Color::BLACK.alpha(0.22) };
    if lifted {
        ui.painter().shadow(shape.translate(vec2(0.0, 0.05 * r.height())), corners, 0.16 * r.width(), Color::BLACK.alpha(0.35));
    }
    if turned < 0.5 {
        return back(ui, shape, corners);
    }
    let ink = ink(&ui.ctx.theme, c);
    ui.painter().fill(shape, corners, paper);
    ui.painter().stroke(shape, corners, 1.0, edge);
    if across < 0.9 {
        return;
    }
    let (w, icon, k) = (r.width(), SUITS[suit(c)], rank(c));
    // The only one with two digits is smaller.
    let size = if k == 9 { 0.19 } else { 0.24 };
    let label = ui.layout_text(RANKS[usize::from(k)], &TextStyle::new(size * w).weight(Weight::Bold), None);
    let x = r.min.x + 0.15 * w;
    let line = rect(x - 0.15 * w, r.min.y + 0.02 * w, 0.3 * w, 0.25 * w);
    ui.painter().text_centered(line, &label, ink, 1.0);
    // Beside the number, so that both are seen where cards lie on each other.
    ui.painter().icon(vec2(r.min.x + 0.38 * w, line.center().y + 0.005 * w), 0.19 * w, icon, ink);
    if covered {
        return;
    }
    let middle = r.center() + vec2(0.0, 0.07 * w);
    if k < 10 {
        let size = if k == 0 { 0.5 } else { 0.22 };
        for &(dx, dy) in signs(k) {
            ui.painter().icon(middle + vec2(dx * w * 1.15, dy * r.height() * 0.86), size * w, icon, ink);
        }
        return;
    }
    // The court: a crown over the letter, in a frame of its own.
    let frame = Rect::from_center_size(middle + vec2(0.0, 0.02 * w), vec2(0.68 * w, 0.92 * w));
    let round = Corners::Round(0.06 * w);
    ui.painter().fill(frame, round, ink.alpha(if dark { 0.14 } else { 0.08 }));
    ui.painter().stroke(frame, round, 1.0, ink.alpha(0.4));
    let hat = [icons::STAR, icons::GEM_SOLID, icons::CROWN_SOLID][usize::from(k - 10)];
    ui.painter().icon(vec2(middle.x, frame.min.y + 0.2 * w), 0.24 * w, hat, ink);
    let letter = rect(frame.min.x, frame.min.y + 0.3 * w, frame.width(), 0.36 * w);
    table::label(ui, letter, RANKS[usize::from(k)], 0.36 * w, Weight::Bold, ink, 1.0);
    ui.painter().icon(vec2(middle.x, frame.max.y - 0.14 * w), 0.17 * w, icon, ink);
}

fn back(ui: &mut Ui, r: Rect, corners: Corners) {
    let accent = ui.ctx.theme.accent;
    let (base, line) = (accent.lerp(Color::BLACK, 0.25), Color::WHITE.alpha(0.28));
    ui.painter().fill(r, corners, base);
    ui.painter().stroke(r, corners, 1.0, Color::BLACK.alpha(0.35));
    if r.width() * TALL < 0.8 * r.height() {
        return;
    }
    let inner = r.shrink(0.07 * r.width());
    let round = Corners::Round(0.05 * r.width());
    ui.painter().stroke(inner, round, (0.018 * r.width()).max(1.0), line);
    // Lines across in both directions, inside of the frame.
    let step = 0.18 * r.width();
    let inside = Outline::new(inner.shrink(2.0), round);
    let mut p = ui.painter().inside(inside);
    let mut d = -inner.height();
    while d < inner.width() {
        p.line(vec2(inner.min.x + d, inner.max.y), vec2(inner.min.x + d + inner.height(), inner.min.y), 1.0, line);
        p.line(vec2(inner.min.x + d, inner.min.y), vec2(inner.min.x + d + inner.height(), inner.max.y), 1.0, line);
        d += step;
    }
}

/// A place without a card.
pub fn place(ui: &mut Ui, r: Rect, icon: Option<Icon>) {
    let (fill, edge, faint) = (ui.surface.fill(), ui.surface.separator(), ui.surface.tertiary());
    let corners = corners(r);
    ui.painter().fill(r, corners, fill);
    ui.painter().stroke(r, corners, 1.0, edge);
    if let Some(i) = icon {
        ui.painter().icon(r.center(), 0.42 * r.width(), i, faint);
    }
}
