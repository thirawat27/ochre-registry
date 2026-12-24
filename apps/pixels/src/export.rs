//! Writes PNG files with clear parts, and GIF files that move.

use crate::art::{Art, CLEAR, Pixel, by_count};

/// Every pixel becomes a square of `k` by `k`.
fn enlarge(pixels: &[Pixel], w: usize, k: usize) -> Vec<Pixel> {
    let row = |r: &[Pixel]| r.iter().flat_map(|&p| std::iter::repeat_n(p, k)).collect::<Vec<_>>();
    pixels.chunks(w).flat_map(|r| row(r).repeat(k)).collect()
}

fn png(pixels: &[Pixel], w: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(pixels.len() * 4 + pixels.len() / w);
    for r in pixels.chunks(w) {
        // No filter: areas of one color are small as they are.
        raw.push(0);
        raw.extend(r.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]));
    }
    // The packed data of a gzip file stands between a head of 10 and a tail of 8 bytes.
    let packed = archive::gzip(&raw);
    let mut data = vec![0x78, 0x9c];
    data.extend(&packed[10..packed.len() - 8]);
    let (mut a, mut b) = (1u32, 0u32);
    for v in &raw {
        a = (a + u32::from(*v)) % 65_521;
        b = (b + a) % 65_521;
    }
    data.extend((b << 16 | a).to_be_bytes());
    let mut head = Vec::new();
    head.extend((w as u32).to_be_bytes());
    head.extend(((pixels.len() / w) as u32).to_be_bytes());
    // 8 bits each of red, green, blue and alpha.
    head.extend([8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, body) in [(b"IHDR", &head), (b"IDAT", &data), (b"IEND", &Vec::new())] {
        out.extend((body.len() as u32).to_be_bytes());
        let all: Vec<u8> = kind.iter().chain(body).copied().collect();
        out.extend(&all);
        out.extend(archive::crc32(&all).to_be_bytes());
    }
    out
}

/// One frame.
pub fn still(a: &Art, frame: usize, k: usize) -> Vec<u8> {
    png(&enlarge(&a.frames[frame], a.w, k), a.w * k)
}

/// All frames side by side.
pub fn sheet(a: &Art, k: usize) -> Vec<u8> {
    let rows = (0..a.h).flat_map(|y| a.frames.iter().flat_map(move |f| f[y * a.w..][..a.w].iter().copied()));
    let wide = a.w * a.frames.len();
    png(&enlarge(&rows.collect::<Vec<_>>(), wide, k), wide * k)
}

/// All frames one after the other, for ever.
pub fn gif(a: &Art, k: usize) -> Vec<u8> {
    let frames: Vec<&[Pixel]> = a.frames.iter().map(|f| f.as_slice()).collect();
    // Place 0 is for what is clear. More than 255 colors have to share.
    let mut colors = by_count(&frames);
    colors.truncate(255);
    let place = |p: Pixel| {
        if p == CLEAR {
            return 0;
        }
        let far = |c: Pixel| (0..3).map(|i| ((c >> (8 * i) & 255) as i32 - (p >> (8 * i) & 255) as i32).pow(2)).sum::<i32>();
        colors.iter().position(|c| *c == p).or_else(|| (0..colors.len()).min_by_key(|&i| far(colors[i]))).map_or(0, |i| i as u8 + 1)
    };
    let bits = (1..8).find(|b| 1 << b > colors.len()).unwrap_or(8);
    let mut out = b"GIF89a".to_vec();
    let side = |n: usize| ((n * k) as u16).to_le_bytes();
    out.extend(side(a.w));
    out.extend(side(a.h));
    out.extend([0xf0 | (bits as u8 - 1), 0, 0]);
    for i in 0..1usize << bits {
        let c = if i == 0 { 0 } else { colors.get(i - 1).copied().unwrap_or(0) };
        out.extend([(c >> 16) as u8, (c >> 8) as u8, c as u8]);
    }
    out.extend(b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00");
    let wait = (100 / a.speed.max(1)).max(2) as u16;
    for f in frames {
        // Each frame is taken away before the next one, and color 0 is clear.
        out.extend([0x21, 0xf9, 4, 2 << 2 | 1]);
        out.extend(wait.to_le_bytes());
        out.extend([0, 0, 0x2c, 0, 0, 0, 0]);
        out.extend(side(a.w));
        out.extend(side(a.h));
        out.push(0);
        let places: Vec<u8> = f.iter().map(|p| place(*p)).collect();
        let large: Vec<u8> = places.chunks(a.w).flat_map(|r| r.iter().flat_map(|&p| std::iter::repeat_n(p, k)).collect::<Vec<_>>().repeat(k)).collect();
        let least = bits.max(2) as u8;
        out.push(least);
        for part in lzw(&large, least).chunks(255) {
            out.push(part.len() as u8);
            out.extend(part);
        }
        out.push(0);
    }
    out.push(0x3b);
    out
}

/// Packs places of colors: a row that came before is written as one code.
fn lzw(all: &[u8], least: u8) -> Vec<u8> {
    let clear = 1u16 << least;
    let (mut out, mut hold, mut held) = (Vec::new(), 0u32, 0u32);
    let mut put = |code: u16, bits: u32| {
        hold |= u32::from(code) << held;
        held += bits;
        while held >= 8 {
            out.push(hold as u8);
            hold >>= 8;
            held -= 8;
        }
    };
    let mut bits = u32::from(least) + 1;
    let mut known = std::collections::HashMap::<(u16, u8), u16>::new();
    let mut next = clear + 2;
    put(clear, bits);
    let mut now: Option<u16> = None;
    for &p in all {
        let Some(before) = now else {
            now = Some(u16::from(p));
            continue;
        };
        if let Some(&code) = known.get(&(before, p)) {
            now = Some(code);
            continue;
        }
        put(before, bits);
        if next == 4096 {
            put(clear, bits);
            known.clear();
            (next, bits) = (clear + 2, u32::from(least) + 1);
        } else {
            known.insert((before, p), next);
            // The reader is one code behind.
            if next == 1 << bits {
                bits += 1;
            }
            next += 1;
        }
        now = Some(u16::from(p));
    }
    if let Some(code) = now {
        put(code, bits);
        if next == 1 << bits && bits < 12 {
            bits += 1;
        }
    }
    put(clear + 1, bits);
    put(0, 7);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn same(a: &image::Image, pixels: &[Pixel]) -> bool {
        a.pixels.len() == pixels.len() && a.pixels.iter().zip(pixels).all(|(x, y)| x == y || x >> 24 == 0 && *y == CLEAR)
    }

    /// A picture in which hardly two pixels are alike.
    fn wild(colors: u32) -> Art {
        let mut a = Art::new(64, 64);
        let mut n = 1u32;
        a.frames = vec![Arc::new(
            (0..4096)
                .map(|_| {
                    n = n.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    0xff00_0000 | ((n >> 8) % colors * 1021)
                })
                .collect(),
        )];
        a
    }

    #[test]
    fn a_png_is_read_as_it_was() {
        let a = Art::example();
        let p = image::decode(&still(&a, 1, 1)).expect("a picture");
        assert_eq!((p.width, p.height), (16, 16));
        assert!(same(&p, &a.frames[1]));
        let p = image::decode(&still(&a, 1, 4)).expect("a picture");
        assert_eq!((p.width, p.height), (64, 64));
        assert_eq!(p.pixels[4 * 64 * 6 + 4 * 6], a.frames[1][16 * 6 + 6]);
        let s = image::decode(&sheet(&a, 1)).expect("a picture");
        assert_eq!((s.width, s.height), (64, 16));
        assert!((0..256).all(|i| s.pixels[i / 16 * 64 + 48 + i % 16] == a.frames[3][i]));
    }

    #[test]
    fn a_gif_is_read_as_it_was() {
        for a in [Art::example(), Art::new(8, 8), wild(2), wild(5), wild(200)] {
            for k in [1, 3] {
                let g = image::decode(&gif(&a, k)).expect("a picture");
                assert_eq!((g.width as usize, g.height as usize), (a.w * k, a.h * k));
                assert!(same(&g, &enlarge(&a.frames[0], a.w, k)), "{} colors, {k} times", by_count(&[&a.frames[0]]).len());
            }
        }
    }

    #[test]
    fn many_colors_become_the_nearest_ones() {
        let a = wild(3000);
        let g = image::decode(&gif(&a, 1)).expect("a picture");
        assert!(by_count(&[&g.pixels]).len() <= 255);
        assert!(g.pixels.iter().all(|p| p >> 24 == 255));
    }

    #[test]
    fn a_gif_has_all_frames_and_their_time() {
        let a = Art { speed: 5, ..Art::example() };
        let g = gif(&a, 1);
        let marks: Vec<usize> = g.windows(4).enumerate().filter(|w| w.1 == [0x21, 0xf9, 4, 9]).map(|w| w.0).collect();
        assert_eq!(marks.len(), 4);
        assert!(marks.iter().all(|m| g[m + 4..m + 6] == [20, 0]), "a fifth of a second");
    }
}
