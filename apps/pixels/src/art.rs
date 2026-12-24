//! A small picture with one or more frames, and the tools that change its pixels.

use std::collections::HashMap;
use std::sync::Arc;

/// Opaque red, green and blue as `0xffRRGGBB`, or 0 for nothing.
pub type Pixel = u32;
pub const CLEAR: Pixel = 0;

pub const SIDES: [usize; 6] = [8, 16, 24, 32, 48, 64];
pub const MOST: usize = 64;
pub const MAX_FRAMES: usize = 64;
pub const MAX_COLORS: usize = 32;
pub const SPEED: (u32, u32) = (1, 24);

/// The palettes to choose from.
pub const PALETTES: [(&str, [u32; 16]); 3] = [
    (
        "Earth",
        [
            0x1f1a24, 0x4a3b47, 0x8a7a86, 0xcfc3c7, 0xfbf3e4, 0xb8452a, 0xe0912f, 0xf6cf68, 0x5c8f3a, 0x9cc75a, 0x1f8a85, 0x62b8de, 0x3d4fb0, 0x7b4590,
            0xd8587c, 0xf5b59a,
        ],
    ),
    (
        "Soft",
        [
            0x3b3a4a, 0x66647a, 0x9b98ad, 0xd4d1de, 0xfdfbff, 0xe88b8b, 0xf2b58a, 0xf6e3a1, 0xb6d99a, 0x8fccae, 0x8ecbd9, 0x93b1e6, 0xaaa0e4, 0xcf9fdb,
            0xeaa5c6, 0xb58f7a,
        ],
    ),
    (
        "Grays",
        [
            0x000000, 0x111111, 0x222222, 0x333333, 0x444444, 0x555555, 0x666666, 0x777777, 0x888888, 0x999999, 0xaaaaaa, 0xbbbbbb, 0xcccccc, 0xdddddd,
            0xeeeeee, 0xffffff,
        ],
    ),
];

pub fn palette(i: usize) -> Vec<Pixel> {
    PALETTES[i].1.iter().map(|c| 0xff00_0000 | c).collect()
}

/// The pixels of a frame, row by row. Frames that did not change are shared with older states.
pub type Frame = Arc<Vec<Pixel>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Art {
    pub w: usize,
    pub h: usize,
    pub frames: Vec<Frame>,
    /// Frames in a second.
    pub speed: u32,
    pub palette: Vec<Pixel>,
}

impl Art {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, frames: vec![Arc::new(vec![CLEAR; w * h])], speed: 6, palette: palette(0) }
    }

    /// A heart that beats, to see how frames work.
    pub fn example() -> Self {
        const HEART: [&str; 11] = [
            "..xxx...xxx..",
            ".xrrrx.xrrrx.",
            "xrwwrrxrrrrdx",
            "xrwrrrrrrrrdx",
            "xrrrrrrrrrrdx",
            ".xrrrrrrrrdx.",
            "..xrrrrrrdx..",
            "...xrrrrdx...",
            "....xrrdx....",
            ".....xdx.....",
            "......x......",
        ];
        let mut a = Self::new(16, 16);
        a.speed = 5;
        let draw = |big: bool, up: usize| {
            let mut f = vec![CLEAR; 256];
            for (y, row) in HEART.iter().enumerate() {
                for (x, c) in row.bytes().enumerate() {
                    let c = match c {
                        b'x' => 0xff4a_1f33,
                        b'r' => 0xffd8_587c,
                        b'd' => 0xffb0_3a63,
                        b'w' => 0xffff_d9e2,
                        _ => continue,
                    };
                    // The small one leaves out a column on each side, and a row.
                    let (x, y) = if big { (x, y) } else { (x - usize::from(x > 3) - usize::from(x > 9), y - usize::from(y > 4)) };
                    f[(y + 3 - up) * 16 + x + 1 + usize::from(!big)] = c;
                }
            }
            Arc::new(f)
        };
        a.frames = vec![draw(false, 0), draw(true, 0), draw(true, 1), draw(true, 0)];
        a
    }

    /// Changes one frame.
    pub fn edit(&mut self, i: usize) -> Canvas<'_> {
        Canvas { w: self.w, h: self.h, pixels: Arc::make_mut(&mut self.frames[i]), mirror: false }
    }

    pub fn to_text(&self) -> String {
        let hex = |c: Pixel| format!("{:06x}", c & 0xff_ffff);
        let mut out = format!("pixels 1\nsize {} {}\nspeed {}\npalette", self.w, self.h, self.speed);
        self.palette.iter().for_each(|c| out += &format!(" {}", hex(*c)));
        for f in &self.frames {
            // Runs of the same color: how many, and which.
            out += "\nframe";
            for run in f.chunk_by(|a, b| a == b) {
                out += &if run[0] == CLEAR { format!(" {}-", run.len()) } else { format!(" {}*{}", run.len(), hex(run[0])) };
            }
        }
        out + "\n"
    }

    pub fn parse(text: &str) -> Option<Self> {
        let color = |s: &str| (s.len() == 6).then(|| u32::from_str_radix(s, 16).ok()).flatten().map(|c| 0xff00_0000 | c);
        let mut lines = text.lines();
        if lines.next()?.trim() != "pixels 1" {
            return None;
        }
        let mut size = lines.next()?.strip_prefix("size ")?.split(' ').map(|n| n.parse::<usize>().ok().filter(|n| (1..=MOST).contains(n)));
        let mut a = Self { frames: Vec::new(), ..Self::new(size.next()??, size.next()??) };
        for l in lines.filter(|l| !l.is_empty()) {
            let (kind, rest) = l.split_once(' ').unwrap_or((l, ""));
            match kind {
                "speed" => a.speed = rest.parse().ok().filter(|s| (SPEED.0..=SPEED.1).contains(s))?,
                "palette" => a.palette = rest.split_whitespace().take(MAX_COLORS).map(color).collect::<Option<_>>()?,
                "frame" if a.frames.len() < MAX_FRAMES => {
                    let mut f = Vec::with_capacity(a.w * a.h);
                    for run in rest.split_whitespace() {
                        let (n, c) = match run.strip_suffix('-') {
                            Some(n) => (n, CLEAR),
                            None => run.split_once('*').and_then(|(n, c)| Some((n, color(c)?)))?,
                        };
                        let n = n.parse::<usize>().ok().filter(|n| f.len() + n <= a.w * a.h)?;
                        f.resize(f.len() + n, c);
                    }
                    if f.len() != a.w * a.h {
                        return None;
                    }
                    a.frames.push(Arc::new(f));
                }
                _ => return None,
            }
        }
        (!a.frames.is_empty()).then_some(a)
    }
}

/// One frame while it is changed.
pub struct Canvas<'a> {
    pub w: usize,
    pub h: usize,
    pub pixels: &'a mut Vec<Pixel>,
    /// The right half does what the left one does.
    pub mirror: bool,
}

pub type Point = (i32, i32);

impl Canvas<'_> {
    fn one(&mut self, (x, y): Point, c: Pixel) {
        if (0..self.w as i32).contains(&x) && (0..self.h as i32).contains(&y) {
            self.pixels[y as usize * self.w + x as usize] = c;
        }
    }

    /// A square dot of a size around a point.
    pub fn dot(&mut self, (x, y): Point, size: i32, c: Pixel) {
        let from = (size - 1) / 2;
        for dy in 0..size {
            for dx in 0..size {
                let p = (x - from + dx, y - from + dy);
                self.one(p, c);
                if self.mirror {
                    self.one((self.w as i32 - 1 - p.0, p.1), c);
                }
            }
        }
    }

    pub fn line(&mut self, a: Point, b: Point, size: i32, c: Pixel) {
        let (dx, dy) = ((b.0 - a.0).abs(), -(b.1 - a.1).abs());
        let (sx, sy) = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let (mut p, mut rest) = (a, dx + dy);
        loop {
            self.dot(p, size, c);
            if p == b {
                return;
            }
            let twice = 2 * rest;
            if twice >= dy {
                rest += dy;
                p.0 += sx;
            }
            if twice <= dx {
                rest += dx;
                p.1 += sy;
            }
        }
    }

    pub fn frame(&mut self, a: Point, b: Point, size: i32, c: Pixel) {
        self.line(a, (b.0, a.1), size, c);
        self.line((b.0, a.1), b, size, c);
        self.line(b, (a.0, b.1), size, c);
        self.line((a.0, b.1), a, size, c);
    }

    /// An ellipse that touches the four sides of a rectangle.
    pub fn ellipse(&mut self, a: Point, b: Point, size: i32, c: Pixel) {
        let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        let (rx, ry) = ((x1 - x0) as f32 / 2.0, (y1 - y0) as f32 / 2.0);
        let (mx, my) = (x0 as f32 + rx, y0 as f32 + ry);
        // Once for each column and once for each row, so that no gap is left.
        for x in x0..=x1 {
            let t = if rx > 0.0 { (x as f32 - mx) / rx } else { 0.0 };
            let d = ry * (1.0 - t * t).max(0.0).sqrt();
            self.dot((x, (my - d).round() as i32), size, c);
            self.dot((x, (my + d).round() as i32), size, c);
        }
        for y in y0..=y1 {
            let t = if ry > 0.0 { (y as f32 - my) / ry } else { 0.0 };
            let d = rx * (1.0 - t * t).max(0.0).sqrt();
            self.dot(((mx - d).round() as i32, y), size, c);
            self.dot(((mx + d).round() as i32, y), size, c);
        }
    }

    /// Fills everything of one color that hangs together.
    pub fn fill(&mut self, p: Point, c: Pixel) {
        let index = |(x, y): Point| ((0..self.w as i32).contains(&x) && (0..self.h as i32).contains(&y)).then(|| y as usize * self.w + x as usize);
        let Some(first) = index(p) else { return };
        let old = self.pixels[first];
        if old == c {
            return;
        }
        let mut open = vec![p];
        while let Some((x, y)) = open.pop() {
            let Some(i) = index((x, y)).filter(|&i| self.pixels[i] == old) else { continue };
            self.pixels[i] = c;
            open.extend([(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]);
        }
    }

    /// Moves everything. What leaves on one side comes back on the other.
    pub fn shift(&mut self, (dx, dy): Point) {
        let old = self.pixels.clone();
        for y in 0..self.h {
            for x in 0..self.w {
                let (u, v) = ((x as i32 - dx).rem_euclid(self.w as i32) as usize, (y as i32 - dy).rem_euclid(self.h as i32) as usize);
                self.pixels[y * self.w + x] = old[v * self.w + u];
            }
        }
    }

    pub fn flip(&mut self) {
        self.pixels.chunks_mut(self.w).for_each(<[Pixel]>::reverse);
    }
}

/// Makes a picture out of a file: as it is when it is small, else as large as it fits.
pub fn import(all: &image::Image) -> Art {
    let (w, h) = (all.width.max(1), all.height.max(1));
    let most = MOST as u32;
    let small = if w > most || h > most {
        let k = most as f32 / w.max(h) as f32;
        all.scaled(((w as f32 * k).round() as u32).max(1), ((h as f32 * k).round() as u32).max(1))
    } else {
        all.clone()
    };
    let mut a = Art::new(small.width as usize, small.height as usize);
    let pixels: Vec<Pixel> = small.pixels.iter().map(|p| if p >> 24 < 128 { CLEAR } else { p | 0xff00_0000 }).collect();
    let colors = by_count(&[&pixels]);
    if !colors.is_empty() {
        a.palette = colors.into_iter().take(16).collect();
        a.palette.sort_by_key(|c| (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255));
    }
    a.frames = vec![Arc::new(pixels)];
    a
}

/// All colors, those with the most pixels first.
pub fn by_count(frames: &[&[Pixel]]) -> Vec<Pixel> {
    let mut counts: HashMap<Pixel, usize> = HashMap::new();
    frames.iter().flat_map(|f| f.iter()).filter(|p| **p != CLEAR).for_each(|p| *counts.entry(*p).or_default() += 1);
    let mut all: Vec<(Pixel, usize)> = counts.into_iter().collect();
    all.sort_by_key(|c| (std::cmp::Reverse(c.1), c.0));
    all.into_iter().map(|c| c.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Pixel = 0xffff_0000;

    /// Draws on a picture of 7 by 5 and shows it as text.
    fn drawn(how: impl FnOnce(&mut Canvas)) -> String {
        let mut a = Art::new(7, 5);
        how(&mut a.edit(0));
        let rows: Vec<String> = a.frames[0].chunks(7).map(|r| r.iter().map(|p| if *p == CLEAR { '.' } else { '#' }).collect()).collect();
        rows.join("/")
    }

    #[test]
    fn lines_and_shapes_have_no_gaps() {
        assert_eq!(drawn(|c| c.line((0, 0), (6, 4), 1, RED)), "#....../.##..../...#.../....##./......#");
        assert_eq!(drawn(|c| c.frame((1, 1), (5, 3), 1, RED)), "......./.#####./.#...#./.#####./.......");
        assert_eq!(drawn(|c| c.ellipse((1, 0), (5, 4), 1, RED)), "..###../.#...#./.#...#./.#...#./..###..");
        assert_eq!(drawn(|c| c.dot((3, 2), 3, RED)), "......./..###../..###../..###../.......");
        assert_eq!(drawn(|c| c.line((3, 3), (3, 3), 1, RED)), "......./......./......./...#.../.......");
    }

    #[test]
    fn nothing_is_drawn_outside() {
        assert_eq!(drawn(|c| c.dot((0, 0), 3, RED)), "##...../##...../......./......./.......");
        assert_eq!(drawn(|c| c.ellipse((-9, -9), (90, 90), 1, RED)).len(), 39);
        assert_eq!(drawn(|c| c.fill((-1, 2), RED)), "......./......./......./......./.......");
    }

    #[test]
    fn a_mirror_draws_both_halves() {
        let both = drawn(|c| {
            c.mirror = true;
            c.line((0, 0), (2, 2), 1, RED);
        });
        assert_eq!(both, "#.....#/.#...#./..#.#../......./.......");
    }

    #[test]
    fn filling_stops_at_other_colors() {
        let inside = drawn(|c| {
            c.frame((1, 0), (5, 4), 1, RED);
            c.fill((3, 2), RED);
        });
        assert_eq!(inside, ".#####./.#####./.#####./.#####./.#####.");
        let corner = drawn(|c| {
            c.line((0, 1), (1, 0), 1, RED);
            c.fill((0, 0), RED);
        });
        assert_eq!(corner, "##...../#....../......./......./.......", "not through corners");
    }

    #[test]
    fn moving_goes_round_and_flipping_twice_changes_nothing() {
        assert_eq!(
            drawn(|c| {
                c.dot((6, 4), 1, RED);
                c.shift((1, 1));
            }),
            "#....../......./......./......./......."
        );
        let mut a = Art::example();
        let before = a.clone();
        a.edit(0).flip();
        assert!(a != before);
        a.edit(0).flip();
        assert!(a == before);
    }

    #[test]
    fn the_file_gives_back_what_was_written() {
        let a = Art::example();
        assert!(a.frames.len() == 4 && a.frames.iter().all(|f| f.iter().any(|p| *p != CLEAR)));
        assert_eq!(Art::parse(&a.to_text()).as_ref(), Some(&a));
        assert!(a.to_text().len() < 6000);
        let good = "pixels 1\nsize 2 1\nspeed 6\npalette ff0000\nframe 1- 1*ff0000\n";
        assert_eq!(Art::parse(good).map(|a| a.frames[0].to_vec()), Some(vec![CLEAR, RED]));
        for (from, to) in [
            ("1-", "2-"),
            ("1-", "0-"),
            ("ff0000\nf", "red\nf"),
            ("size 2", "size 99"),
            ("size 2", "size 0"),
            ("pixels 1", "pixels 2"),
            ("speed 6", "speed 0"),
            ("1*ff", "1*f"),
        ] {
            assert_eq!(Art::parse(&good.replacen(from, to, 1)), None, "{from} -> {to}");
        }
        assert_eq!(Art::parse("pixels 1\nsize 2 1\n"), None, "without a frame");
    }

    #[test]
    fn files_are_made_small() {
        let large = image::Image { width: 200, height: 100, pixels: vec![RED; 20_000] };
        let a = import(&large);
        assert_eq!((a.w, a.h, a.frames[0][0], a.palette.as_slice()), (64, 32, RED, &[RED][..]));
        let small = image::Image { width: 3, height: 1, pixels: vec![RED, 0x10ff_0000, 0xf0ff_0000] };
        assert_eq!(*import(&small).frames[0], [RED, CLEAR, RED]);
    }
}
