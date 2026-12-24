//! The icon of an app: a sign on a colored ground, or squares drawn by hand.

use alovira::{Icon as Sign, icons};

use crate::model::{Icon, SQUARES};

/// The signs to choose from, with their words in project files.
pub const SIGNS: &[(&str, Sign)] = &[
    ("apps", icons::APPS),
    ("star", Sign::Star),
    ("heart", Sign::Heart),
    ("plus", icons::PLUS),
    ("check", icons::CHECK),
    ("list", icons::CHECK_LIST),
    ("clock", icons::CLOCK),
    ("alarm", icons::ALARM_SOLID),
    ("calendar", icons::CALENDAR_SOLID),
    ("calculator", icons::CALCULATOR_SOLID),
    ("baht", icons::BAHT),
    ("chart", icons::BAR_CHART),
    ("book", icons::BOOK_SOLID),
    ("chat", icons::CHAT_SOLID),
    ("bell", icons::BELL_SOLID),
    ("bolt", icons::BOLT),
    ("cloud", icons::CLOUD_SUN_SOLID),
    ("camera", icons::CAMERA_SOLID),
    ("cart", icons::CART),
    ("coffee", icons::COFFEE_SOLID),
    ("dice", icons::DICE_SOLID),
    ("chess", icons::CHESS_SOLID),
    ("brain", icons::BRAIN_SOLID),
    ("brush", icons::BRUSH_SOLID),
    ("cat", icons::CAT_SOLID),
    ("flame", icons::FLAME_SOLID),
    ("flag", icons::FLAG_SOLID),
    ("code", icons::CODE),
];

pub const COLORS: [u32; 12] =
    [0xd9_822b, 0x0f_9d9a, 0x5b_5bd6, 0xd6_457a, 0x5b_9a3c, 0x6b_7280, 0xc8_323c, 0xf2_bd58, 0x2b_7bd9, 0x7a_4b2a, 0x1f_2937, 0xff_ffff];

pub const SIDE: usize = 128;
/// Points for one pixel in each direction, for smooth edges.
const FINE: usize = 3;

pub fn find(word: &str) -> Option<usize> {
    SIGNS.iter().position(|s| s.0 == word)
}

/// How much of a rounded square with this distance to its edge covers a place, from 0 to 1.
fn inside(x: f32, y: f32) -> bool {
    let (half, corner) = (0.5 * SIDE as f32 - 4.0, 28.0);
    let (dx, dy) = ((x - 0.5 * SIDE as f32).abs(), (y - 0.5 * SIDE as f32).abs());
    let (ex, ey) = ((dx - half + corner).max(0.0), (dy - half + corner).max(0.0));
    dx <= half && dy <= half && ex * ex + ey * ey <= corner * corner
}

/// How much the sign covers each pixel.
fn sign(icon: &Icon) -> Vec<u8> {
    let side = SIDE * 5 / 8;
    let drawn = SIGNS[icon.sign.min(SIGNS.len() - 1)].1.rasterize(side as u32);
    let mut all = vec![0; SIDE * SIDE];
    let from = (SIDE - side) / 2;
    for (y, row) in drawn.chunks(side).enumerate() {
        all[(from + y) * SIDE + from..][..side].copy_from_slice(row);
    }
    all
}

/// The picture: red, green, blue and how solid it is, row by row.
pub fn draw(icon: &Icon) -> Vec<u8> {
    let signs = if icon.squares.is_none() { sign(icon) } else { Vec::new() };
    let mut out = Vec::with_capacity(4 * SIDE * SIDE);
    for i in 0..SIDE * SIDE {
        let (x, y) = (i % SIDE, i / SIDE);
        let points = (0..FINE * FINE).filter(|p| {
            let at = |n: usize, p: usize| n as f32 + (p as f32 + 0.5) / FINE as f32;
            inside(at(x, p % FINE), at(y, p / FINE))
        });
        let solid = points.count() * 255 / (FINE * FINE);
        let part = |c: u32, i: usize| c >> (16 - 8 * i) & 0xff;
        let square = icon.squares.as_ref().and_then(|s| s.get(y * SQUARES / SIDE * SQUARES + x * SQUARES / SIDE).copied().flatten());
        let much = signs.get(i).copied().unwrap_or(0) as u32;
        // A little light from above.
        let lit = |c: u32| (c * (270 - 28 * y as u32 / SIDE as u32) / 256).min(255);
        for i in 0..3 {
            let ground = lit(part(icon.ground, i));
            out.push(match square {
                Some(c) => part(c, i) as u8,
                None => ((ground * (255 - much) + part(icon.ink, i) * much) / 255) as u8,
            });
        }
        out.push(solid as u8);
    }
    out
}

/// The same as a PNG file. It is packed again in the app file, so it is not packed here.
pub fn png(icon: &Icon) -> Vec<u8> {
    let pixels = draw(icon);
    let mut raw = Vec::with_capacity(pixels.len() + SIDE);
    for row in pixels.chunks(4 * SIDE) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut packed = vec![0x78, 0x01];
    let parts = raw.chunks(0xffff).count();
    for (i, part) in raw.chunks(0xffff).enumerate() {
        packed.push(u8::from(i + 1 == parts));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend_from_slice(part);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), v| {
        let a = (a + u32::from(*v)) % 65521;
        (a, (b + a) % 65521)
    });
    packed.extend((b << 16 | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let side = (SIDE as u32).to_be_bytes();
    let head = [&side[..], &side, &[8, 6, 0, 0, 0]].concat();
    for (name, data) in [(b"IHDR", &head), (b"IDAT", &packed), (b"IEND", &Vec::new())] {
        out.extend((data.len() as u32).to_be_bytes());
        let both = [&name[..], data].concat();
        out.extend_from_slice(&both);
        out.extend(archive::crc32(&both).to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_the_picture() {
        let mut icon = Icon { sign: 3, ..Icon::default() };
        for squares in [None, Some(vec![Some(0x12_3456); 256])] {
            icon.squares = squares;
            let read = image::decode_png(&png(&icon)).unwrap();
            assert_eq!((read.width, read.height), (128, 128));
            let own: Vec<u32> = draw(&icon).chunks(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect();
            assert!(read.pixels.iter().zip(&own).all(|(a, b)| a == b || (a >> 24 == 0 && b >> 24 == 0)));
            assert_eq!((own[0] >> 24, own[64 * 128 + 64] >> 24), (0, 255));
        }
        assert_eq!(draw(&icon)[4 * (64 * 128 + 64)..][..3], [0x12, 0x34, 0x56]);
        assert!(SIGNS.iter().all(|s| find(s.0).is_some()));
    }
}
