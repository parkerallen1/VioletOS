//! The bank of symbols: about a hundred of the Mulberry Symbols, drawn for AAC (symbols/symbols.txt
//! names them, tools/aac_symbols.py packs them; CC BY-SA 4.0, symbols/LICENSE.txt), and the photos
//! a person takes for a tile. Both are 128 x 128 RGBA, kept compressed and scaled once per size.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use violet::Canvas;

static BIN: &[u8] = include_bytes!("../symbols/symbols.bin");
const LIST: &str = include_str!("../symbols/symbols.txt");
/// The side of a picture as it is stored.
pub const SIDE: usize = 128;

pub struct Symbol {
    pub id: &'static str,
    pub word: &'static str,
    /// The Material icon QuickTalkAI shows in its place (share.rs).
    pub material: u32,
}

/// Every symbol, in the order of symbols.bin.
pub fn all() -> &'static [Symbol] {
    static ALL: OnceLock<Vec<Symbol>> = OnceLock::new();
    ALL.get_or_init(|| {
        LIST.lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| {
                let mut part = line.split('|');
                let (id, word) = (part.next()?, part.next()?);
                let material = u32::from_str_radix(part.nth(1)?.trim_start_matches("0x"), 16).ok()?;
                Some(Symbol { id, word, material })
            })
            .collect()
    })
}

pub fn find(id: &str) -> Option<usize> {
    all().iter().position(|s| s.id == id)
}

/// The symbol for a word as it is typed: "Want" and "want" are the same, and so is a symbol's id.
pub fn for_word(word: &str) -> Option<usize> {
    let word = word.trim().to_lowercase();
    all().iter().position(|s| s.word.to_lowercase() == word || s.id == word)
}

fn stored(index: usize) -> Option<Vec<u8>> {
    let word = |at: usize| Some(u32::from_le_bytes(BIN.get(at..at + 4)?.try_into().ok()?) as usize);
    let (from, to) = (word(8 + 4 * index)?, word(12 + 4 * index)?);
    unpack(BIN.get(from..to)?)
}

/// A stored picture's RGBA; None when it is not one.
pub fn unpack(packed: &[u8]) -> Option<Vec<u8>> {
    let size = SIDE * SIDE * 4;
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed, size).ok().filter(|px| px.len() == size)
}

pub fn pack(rgba: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(rgba, 6)
}

/// What a tile shows.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Picture {
    Symbol(usize),
    /// A photo, by its file's path.
    Photo(String),
}

/// Pictures at the sizes they are drawn at.
#[derive(Default)]
pub struct Gallery {
    kept: RefCell<HashMap<(Picture, usize), Option<Rc<Vec<[u8; 4]>>>>>,
}

impl Gallery {
    /// Draw a picture `side` device pixels square with its top left at (x, y). False when there is
    /// no such picture (a photo whose file has gone): the caller shows something else.
    pub fn draw(&self, cv: &mut Canvas, picture: &Picture, x: i32, y: i32, side: i32) -> bool {
        if side <= 0 {
            return true;
        }
        let side = side as usize;
        let kept = self.kept.borrow().get(&(picture.clone(), side)).cloned();
        let scaled = kept.unwrap_or_else(|| {
            let raw = match picture {
                Picture::Symbol(index) => stored(*index),
                Picture::Photo(path) => std::fs::read(path).ok().and_then(|packed| unpack(&packed)),
            };
            let made = raw.map(|raw| Rc::new(scale(&raw, side)));
            self.kept.borrow_mut().insert((picture.clone(), side), made.clone());
            made
        });
        let Some(px) = scaled else { return false };
        let clip = cv.clip();
        for row in 0..side {
            let at = y + row as i32;
            if at < clip.y0 || at >= clip.y1 {
                continue;
            }
            for (col, &[r, g, b, a]) in px[row * side..(row + 1) * side].iter().enumerate() {
                if a > 0 {
                    cv.blend8(x + col as i32, at, violet::canvas::rgb(r, g, b), a);
                }
            }
        }
        true
    }
}

/// A stored picture at another size: each pixel is the mean of what it covers, colours weighed by
/// their alpha so no dark fringe appears round a shape.
fn scale(raw: &[u8], side: usize) -> Vec<[u8; 4]> {
    let step = SIDE as f32 / side as f32;
    let reach = step.max(1.0);
    // for each output pixel along one axis: the stored pixels under it and their weights
    let spans: Vec<Vec<(usize, f32)>> = (0..side)
        .map(|i| {
            let middle = (i as f32 + 0.5) * step;
            let (from, to) = (middle - reach / 2.0, middle + reach / 2.0);
            (from.floor().max(0.0) as usize..(to.ceil() as usize).min(SIDE))
                .map(|p| (p, (to.min(p as f32 + 1.0) - from.max(p as f32)).max(0.0)))
                .filter(|&(_, w)| w > 0.0)
                .collect()
        })
        .collect();
    let mut out = Vec::with_capacity(side * side);
    for rows in &spans {
        for cols in &spans {
            let (mut sum, mut alpha, mut weight) = ([0.0f32; 3], 0.0, 0.0);
            for &(y, wy) in rows {
                for &(x, wx) in cols {
                    let p = &raw[(y * SIDE + x) * 4..][..4];
                    let (w, a) = (wx * wy, p[3] as f32);
                    for c in 0..3 {
                        sum[c] += p[c] as f32 * a * w;
                    }
                    alpha += a * w;
                    weight += w;
                }
            }
            let colour = |c: usize| if alpha > 0.0 { (sum[c] / alpha).round() as u8 } else { 0 };
            out.push([colour(0), colour(1), colour(2), (alpha / weight.max(1e-6)).round() as u8]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_symbol_named_is_packed_and_has_something_in_it() {
        assert_eq!(&BIN[..4], b"AACS");
        assert_eq!(u16::from_le_bytes([BIN[4], BIN[5]]) as usize, all().len());
        assert_eq!(u16::from_le_bytes([BIN[6], BIN[7]]) as usize, SIDE);
        let mut ids = std::collections::HashSet::new();
        for (i, s) in all().iter().enumerate() {
            assert!(ids.insert(s.id), "{} is named twice", s.id);
            let px = stored(i).unwrap_or_else(|| panic!("{} does not unpack", s.id));
            let inked = px.chunks(4).filter(|p| p[3] > 128).count();
            assert!(inked > 200, "{} is blank ({inked})", s.id);
        }
    }

    #[test]
    fn a_word_finds_its_symbol_however_it_is_typed() {
        assert_eq!(for_word(" Want "), find("want"));
        assert_eq!(for_word("ALL DONE"), find("done"));
        assert_eq!(for_word("i"), find("i"));
        assert_eq!(for_word("helicopter"), None);
    }

    #[test]
    fn scaling_keeps_a_flat_colour_and_leaves_nothing_transparent_tinted() {
        let flat: Vec<u8> = [200, 100, 50, 255].repeat(SIDE * SIDE);
        assert!(scale(&flat, 60).iter().chain(&scale(&flat, 150)).all(|p| *p == [200, 100, 50, 255]));
        let mut half = flat.clone();
        half[..SIDE * SIDE * 2].fill(0);
        assert!(scale(&half, 50).iter().all(|p| p[3] == 0 || p[..3] == [200, 100, 50]));
    }
}
