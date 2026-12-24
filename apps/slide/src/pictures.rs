//! The pictures for the tiles. Three are drawn here, pixel by pixel; the fourth is a file.

/// Width and height of every picture.
pub const SIDE: usize = 480;

type Rgb = [f32; 3];

fn hex(c: u32) -> Rgb {
    [(c >> 16 & 255) as f32, (c >> 8 & 255) as f32, (c & 255) as f32]
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// How much of a pixel is inside, from the distance to the edge in pixels (inside is negative).
fn inside(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn paint(f: impl Fn(f32, f32) -> Rgb) -> Vec<u8> {
    let mut all = Vec::with_capacity(4 * SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let c = f(x as f32, y as f32);
            all.extend(c.map(|v| v.clamp(0.0, 255.0) as u8));
            all.push(255);
        }
    }
    all
}

/// The number of drawn pictures.
pub const DRAWN: usize = 3;

pub fn draw(which: usize) -> Vec<u8> {
    match which {
        0 => paint(mountains),
        1 => paint(balloons),
        _ => paint(garden),
    }
}

/// Mountains behind mountains at sunset, and a lake.
fn mountains(x: f32, y: f32) -> Rgb {
    let shore = 372.0;
    // The lake shows everything upside down, darker and with small waves.
    let wet = y > shore;
    let (u, v) = if wet { (x + 3.0 * (0.5 * y).sin() + 2.0 * (0.21 * y).sin(), 2.0 * shore - y) } else { (x, y) };
    let mut c = mix(hex(0x3d3a78), hex(0xf08a5d), v / 260.0);
    c = mix(c, hex(0xffd28a), (v - 200.0) / 160.0);
    let sun = ((u - 330.0).powi(2) + (v - 190.0).powi(2)).sqrt();
    c = mix(c, hex(0xffe9b8), 0.5 * (1.0 - sun / 150.0).max(0.0));
    c = mix(c, hex(0xfff4d6), inside(sun - 38.0));
    // Flat clouds, so that no part of the sky looks like another.
    for (cx, cy, w, h) in [
        (92.0, 58.0, 74.0, 9.0),
        (140.0, 74.0, 60.0, 7.0),
        (392.0, 44.0, 88.0, 10.0),
        (352.0, 60.0, 50.0, 7.0),
        (250.0, 118.0, 46.0, 6.0),
        (52.0, 158.0, 52.0, 7.0),
        (440.0, 140.0, 40.0, 6.0),
    ] {
        let round = |x: f32, r: f32| ((u - x).abs() - r).max(0.0).hypot(v - cy) - h;
        c = mix(c, mix(hex(0xf3a58c), hex(0xffd9b0), (cy + h - v) / (2.0 * h)), 0.75 * inside(round(cx, w - h)));
    }
    let ridge = |a: f32, b: f32, c: f32| 34.0 * (a * u + b).sin() + 17.0 * (2.3 * a * u + c).sin() + 7.0 * (6.1 * a * u + b * c).sin();
    let far = 236.0 + 1.1 * ridge(0.016, 0.7, 2.0);
    c = mix(c, mix(hex(0x8a5a8c), hex(0xc98499), (v - far) / 120.0), inside(far - v));
    // Snow on the high tops.
    c = mix(c, hex(0xf6dfe0), inside(far - v) * inside(v - 212.0 - 5.0 * (0.35 * u).sin()));
    let near = 292.0 + ridge(0.013, 3.6, 0.4);
    c = mix(c, mix(hex(0x4f3a72), hex(0x76507f), (v - near) / 90.0), inside(near - v));
    // Trees along the shore.
    let tree = |i: f32, size: f32| {
        let d = (u - i).abs();
        let top = shore - size;
        let steps = ((v - top) / 11.0).fract() * 4.0;
        if v < top || v > shore { 9.0 } else { d - (v - top) * 0.26 - steps + 3.0 }
    };
    for k in 0..16 {
        let i = k as f32;
        let place = if k < 9 { 8.0 + 21.0 * i } else { 330.0 + 24.0 * (i - 9.0) };
        c = mix(c, hex(0x231c3f), inside(tree(place, 44.0 + 24.0 * (2.1 * i).sin())));
    }
    if wet { mix(c, hex(0x2c2b5e), 0.32) } else { c }
}

/// Hot air balloons over the clouds.
fn balloons(x: f32, y: f32) -> Rgb {
    let mut c = mix(hex(0x3f9bd8), hex(0xcdeefb), y / 430.0);
    let cloud = |c: Rgb, cx: f32, cy: f32, s: f32| {
        let puffs = [(-46.0, 6.0, 22.0), (-18.0, -8.0, 30.0), (16.0, -4.0, 27.0), (46.0, 8.0, 20.0)];
        let d = puffs.iter().map(|p| ((x - cx - s * p.0).powi(2) + (y - cy - s * p.1).powi(2)).sqrt() - s * p.2).fold(f32::MAX, f32::min);
        let d = d.max(y - cy - 22.0 * s);
        mix(c, mix(hex(0xffffff), hex(0xd3e6f2), (y - cy) / (34.0 * s)), inside(d))
    };
    c = cloud(c, 96.0, 96.0, 0.8);
    c = cloud(c, 402.0, 214.0, 0.9);
    c = cloud(c, 60.0, 330.0, 1.0);
    c = cloud(c, 236.0, 40.0, 0.55);
    c = cloud(c, 440.0, 62.0, 0.7);
    c = cloud(c, 196.0, 128.0, 0.45);
    c = cloud(c, 428.0, 330.0, 0.6);
    for (bx, by, r, a, b) in [(330.0, 92.0, 46.0, 0x7b4590, 0xf2bd58), (118.0, 214.0, 62.0, 0x1f918b, 0xfbf3e4), (292.0, 290.0, 92.0, 0xd8432f, 0xf7c04a)] {
        // The basket and its ropes.
        for side in [-1.0, 1.0] {
            let t = (y - by - 0.8 * r) / (0.75 * r);
            let rope = (x - bx - side * r * (0.5 - 0.36 * t)).abs() - 1.0;
            if (0.0..1.0).contains(&t) {
                c = mix(c, hex(0x5b4636), inside(rope));
            }
        }
        let basket = ((x - bx).abs() - 0.18 * r).max((y - by - 1.68 * r).abs() - 0.14 * r);
        c = mix(c, mix(hex(0xa8713c), hex(0x74481f), (y - by - 1.54 * r) / (0.28 * r)), inside(basket));
        // A ball that gets narrow at its lower end.
        let (dx, dy) = ((x - bx) / r, (y - by) / r);
        let wide = if dy < 0.3 { (1.0 - dy * dy).max(0.0).sqrt() } else { 0.954 - 0.72 * (dy - 0.3) - 0.12 * (dy - 0.3).powi(2) };
        let d = if (-1.0..1.02).contains(&dy) { (dx.abs() - wide) * r * 0.8 } else { 9.0 };
        let across = (dx / wide.max(0.01)).clamp(-1.0, 1.0);
        let stripe = across.asin() * 3.2 + 100.5;
        let edge = (2.0 * (stripe.fract() - 0.5).abs() - 0.5) * r * 0.16;
        let (a, b) = if stripe as i32 % 2 == 0 { (hex(a), hex(b)) } else { (hex(b), hex(a)) };
        let mut skin = if (0.0..1.0).contains(&dy) || dy < 0.0 { a } else { b };
        if (-0.12..0.12).contains(&dy) {
            skin = mix(skin, b, inside(-edge));
        }
        skin = mix(skin, hex(0xffffff), 0.35 * (1.0 - ((dx + 0.35).powi(2) + (dy + 0.4).powi(2)).sqrt() * 1.6).max(0.0));
        skin = mix(skin, hex(0x20143a), 0.32 * (0.6 * dx + 0.5 * dy).max(0.0));
        c = mix(c, skin, inside(d));
    }
    c = cloud(c, 420.0, 432.0, 1.3);
    cloud(c, 176.0, 456.0, 1.5)
}

/// Flowers of different kinds on a green ground.
fn garden(x: f32, y: f32) -> Rgb {
    let mut c = mix(hex(0x2f7d5b), hex(0x1b5a4a), 0.5 + 0.5 * ((0.021 * x).sin() + (0.024 * y + 1.0).sin()) * 0.6);
    let leaf = |c: Rgb, cx: f32, cy: f32, a: f32, s: f32| {
        let (dx, dy) = (x - cx, y - cy);
        let (u, v) = (dx * a.cos() + dy * a.sin(), dy * a.cos() - dx * a.sin());
        let d = v.abs() - 0.34 * s * (1.0 - (u / s).powi(2)).max(0.0) + if u.abs() > s { 9.0 } else { 0.0 };
        let green = mix(hex(0x58a861), hex(0x3f8f56), if v > 0.0 { 1.0 } else { 0.0 });
        mix(mix(c, green, inside(d)), hex(0x9bd08a), inside(v.abs() - 0.8) * inside(u.abs() - 0.9 * s))
    };
    for (k, &(cx, cy)) in
        [(66.0, 190.0), (208.0, 44.0), (258.0, 236.0), (424.0, 214.0), (56.0, 424.0), (232.0, 442.0), (446.0, 440.0), (456.0, 62.0)].iter().enumerate()
    {
        for i in 0..3 {
            c = leaf(c, cx, cy, 1.1 * k as f32 + 1.05 * i as f32, 58.0);
        }
    }
    type Flower = (f32, f32, f32, f32, u32, u32, u32);
    let all: [Flower; 9] = [
        (112.0, 102.0, 74.0, 6.0, 0xf26d7d, 0xc93a5c, 0xffd25e),
        (352.0, 124.0, 86.0, 9.0, 0xffffff, 0xd9d3ee, 0xf4b631),
        (162.0, 318.0, 92.0, 5.0, 0xffb14a, 0xe9722e, 0x7a3b1d),
        (366.0, 340.0, 80.0, 8.0, 0xa98be8, 0x6a4bbf, 0xffe58a),
        (238.0, 176.0, 30.0, 5.0, 0xffe27a, 0xf2b233, 0xb8612a),
        (268.0, 420.0, 34.0, 6.0, 0xff9ec0, 0xe05a90, 0xfff0b0),
        (34.0, 264.0, 32.0, 6.0, 0x9fd8ff, 0x4f9fdc, 0xfff0b0),
        (448.0, 238.0, 36.0, 5.0, 0xff8a76, 0xd94b41, 0xffe58a),
        (36.0, 38.0, 28.0, 5.0, 0xe8c4ff, 0xa673d6, 0xffe58a),
    ];
    for (cx, cy, r, n, light, dark, middle) in all {
        for (k, size) in [(0.0, 1.0), (0.5, 0.72)] {
            let (dx, dy) = (x - cx, y - cy);
            let (d, a) = (dx.hypot(dy), dy.atan2(dx));
            // Distance from the middle line of the next petal, -1 to 1.
            let p = 2.0 * ((a * n / std::f32::consts::TAU + k + cx).rem_euclid(1.0) - 0.5);
            let reach = size * r * (0.62 + 0.38 * (1.0 - p.abs().powi(3)).max(0.0).sqrt()) - 0.24 * r * p.abs().powi(6);
            let petal = mix(hex(dark), hex(light), d / (size * r) + 0.12 - 0.25 * p.abs());
            // A shade on what lies below.
            c = mix(c, hex(0x0f2f2a), 0.28 * (1.0 - (d - reach) / 7.0).clamp(0.0, 1.0));
            c = mix(c, petal, inside(0.8 * (d - reach)));
        }
        let d = (x - cx).hypot(y - cy);
        let grain = 0.5 + 0.5 * ((0.9 * x).sin() * (0.9 * y).sin());
        c = mix(c, mix(hex(middle), hex(0x8a4a1c), 0.45 * grain * d / (0.22 * r)), inside(d - 0.22 * r));
    }
    c
}

/// The largest square in the middle of a file, in the size of the others.
pub fn load(path: &str) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let all = image::decode(&data).map_err(|e| format!("{e:?}"))?;
    square(&all).ok_or_else(|| "the picture is empty".into())
}

fn square(all: &image::Image) -> Option<Vec<u8>> {
    let (w, h) = (all.width as usize, all.height as usize);
    let side = w.min(h);
    if side == 0 || all.pixels.len() < w * h {
        return None;
    }
    let (left, top) = ((w - side) / 2, (h - side) / 2);
    let pixels = (0..side).flat_map(|y| all.pixels[(top + y) * w + left..][..side].iter().copied()).collect();
    let small = image::Image { width: side as u32, height: side as u32, pixels }.scaled(SIDE as u32, SIDE as u32);
    // White shows where the picture is clear.
    let solid = |p: u32| {
        let a = p >> 24;
        [p >> 16 & 255, p >> 8 & 255, p & 255].map(|v| ((v * a + 255 * (255 - a)) / 255) as u8)
    };
    Some(small.pixels.iter().flat_map(|&p| solid(p).into_iter().chain([255])).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drawn_pictures_are_whole_and_different_everywhere() {
        for k in 0..DRAWN {
            let all = draw(k);
            assert_eq!(all.len(), 4 * SIDE * SIDE);
            assert!(all.chunks(4).all(|p| p[3] == 255));
            // Two tiles that look the same would be a puzzle that nobody can finish.
            let tile = |i: usize| {
                let (x, y) = (i % 5 * SIDE / 5, i / 5 * SIDE / 5);
                (0..96).flat_map(|r| all[4 * ((y + r) * SIDE + x)..][..4 * 96].to_vec()).collect::<Vec<u8>>()
            };
            for i in 0..25 {
                for j in 0..i {
                    let apart: u64 = tile(i).iter().zip(tile(j)).map(|(a, b)| u64::from(a.abs_diff(b))).sum();
                    assert!(apart / (96 * 96) > 4, "picture {k}: tiles {i} and {j}");
                }
            }
        }
    }

    #[test]
    fn a_file_is_cut_to_its_middle() {
        // Red, green and blue side by side: only the green part is left.
        let row = [vec![0xffff_0000; 10], vec![0xff00_ff00; 10], vec![0xff00_00ff; 10]].concat();
        let all = image::Image { width: 30, height: 10, pixels: row.repeat(10) };
        let s = square(&all).expect("a picture");
        assert_eq!(s.len(), 4 * SIDE * SIDE);
        assert!(s.chunks(4).all(|p| p == [0, 255, 0, 255]));
        assert_eq!(square(&image::Image { width: 0, height: 5, pixels: vec![] }), None);
        assert!(load("/no/such/file.png").is_err());
    }
}
