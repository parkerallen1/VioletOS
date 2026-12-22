//! A board as one QR code, in QuickTalkAI's own form (lib/board_share.dart there), so a board goes
//! from this phone to that app and back: "QTBOARD1:", then base64url of a zlib stream of
//! {"n": name, "s": size, "t": tiles}. A tile is 0 (empty), the id of one of QuickTalkAI's core
//! tiles, or [id, word, spoken or 0, colour, Material icon, 1, picture]. That app passes over a
//! picture that is not text, so a tile from here has 0 there, and its symbol's id after it.
use miniz_oxide::{deflate, inflate};
use serde_json::{json, Value};

use crate::board::{Board, Tile, BLUE, GRAY, GREEN, NAME_MAX, PINK, SPOKEN_MAX, TILES, WORD_MAX, YELLOW};
use crate::symbols;

const PREFIX: &str = "QTBOARD1:";
/// A longer code has cells too small to read off a phone's screen.
pub const LONGEST: usize = 2300;
/// Material's question mark, which QuickTalkAI also shows for an icon it does not know.
const UNKNOWN: u32 = 0xe30b;

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn to_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 4);
    for part in bytes.chunks(3) {
        let word = part.iter().enumerate().fold(0u32, |w, (i, &b)| w | (b as u32) << (16 - 8 * i));
        for i in 0..=part.len() {
            out.push(DIGITS[(word >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let (mut out, mut word, mut bits) = (Vec::new(), 0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        word = word << 6 | DIGITS.iter().position(|&d| d == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((word >> bits) as u8);
            word &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The board as a code's text. Photos stay on this phone: their tiles go with their symbol.
pub fn encode(board: &Board) -> String {
    let last = board.tiles.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    let tiles: Vec<Value> = board.tiles[..last]
        .iter()
        .map(|tile| {
            let Some(t) = tile else { return json!(0) };
            let icon = symbols::find(&t.symbol).map_or(UNKNOWN, |i| symbols::all()[i].material);
            let spoken = t.spoken.as_ref().map_or(json!(0), |s| json!(s));
            json!([t.id, t.word, spoken, t.color, icon, 1, 0, t.symbol])
        })
        .collect();
    // (QuickTalkAI's "medium" is this board: 24 tiles in the same order)
    let all = json!({ "n": board.name, "s": "medium", "t": tiles }).to_string();
    format!("{PREFIX}{}", to_base64(&deflate::compress_to_vec_zlib(all.as_bytes(), 9)))
}

pub fn is_board(text: &str) -> bool {
    text.trim_start().starts_with(PREFIX)
}

/// A board from a code's text, and whether it had more tiles than fit here.
pub fn decode(text: &str) -> Option<(Board, bool)> {
    let packed = from_base64(text.trim().strip_prefix(PREFIX)?)?;
    let v: Value = serde_json::from_slice(&inflate::decompress_to_vec_zlib_with_limit(&packed, 1 << 18).ok()?).ok()?;
    let rows = v["t"].as_array()?;
    let mut tiles: Vec<Option<Tile>> = rows.iter().take(TILES).map(tile).collect();
    tiles.resize(TILES, None);
    let name = short(v["n"].as_str().unwrap_or("").trim(), NAME_MAX);
    let board = Board { name: if name.is_empty() { "Board".into() } else { name }, tiles };
    Some((board, rows.iter().skip(TILES).any(|t| *t != json!(0))))
}

/// The text cut to what its field holds, in whole characters.
fn short(text: &str, most: usize) -> String {
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

fn tile(v: &Value) -> Option<Tile> {
    if let Some(id) = v.as_str() {
        return core(id);
    }
    let v = v.as_array().filter(|v| v.len() >= 5)?;
    let word = short(v[1].as_str()?.trim(), WORD_MAX);
    let icon = v[4].as_u64().unwrap_or(0) as u32;
    let symbol = match v.get(7).and_then(Value::as_str) {
        Some(id) if symbols::find(id).is_some() => id,
        Some(_) => "",
        // from QuickTalkAI: the symbol of the word, else one that app shows this icon for
        None => symbols::for_word(&word)
            .or_else(|| symbols::all().iter().position(|s| s.material == icon && icon != UNKNOWN))
            .map_or("", |i| symbols::all()[i].id),
    };
    Some(Tile {
        id: v[0].as_str()?.into(),
        spoken: v[2].as_str().map(|s| short(s, SPOKEN_MAX)).filter(|s| !s.is_empty()),
        color: v[3].as_u64().map_or(YELLOW, |c| c as u32 | 0xFF00_0000),
        symbol: symbol.into(),
        word,
        photo: None,
    })
}

/// One of QuickTalkAI's 54 core tiles, sent as its id alone.
fn core(id: &str) -> Option<Tile> {
    let color = match id {
        "i" | "me" | "will" | "want" | "do" | "you" | "it" | "is" | "are" | "see" | "he" | "say" | "have" | "like" | "eat" | "she"
        | "help" | "turn" | "play" | "watch" | "they" | "read" | "put" | "make" | "look" | "we" | "come" | "give" => YELLOW,
        "what" | "where" | "who" | "all_done" => PINK,
        "some" | "all" | "no" | "yes" => GRAY,
        "stop" | "go" => GREEN,
        "on" | "off" | "up" | "down" | "in" | "out" | "more" | "different" | "open" | "close" | "big" | "little" | "good" | "bad" | "fast"
        | "slow" => BLUE,
        _ => return None,
    };
    let word = if id == "i" { "I".into() } else { id.replace('_', " ") };
    let symbol = match id {
        "me" => "i",
        "see" => "look",
        "they" => "we",
        _ => symbols::for_word(&word).map_or("", |i| symbols::all()[i].id),
    };
    Some(Tile { id: id.into(), spoken: None, color, symbol: symbol.into(), word, photo: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_board_sent_is_the_board_received() {
        let mut board = Board::starting(1);
        board.name = "Größe 😀".into();
        board.tiles[5] = None;
        board.tiles[23] = None;
        let t = board.tiles[2].as_mut().unwrap();
        t.word = "Oma".into();
        t.spoken = Some("I want to call \"Oma\"".into());
        t.symbol.clear();
        let text = encode(&board);
        assert!(text.len() < LONGEST, "{}", text.len());
        assert_eq!(decode(&text), Some((board, false)));
        // and a photo stays here
        let mut board = Board::starting(0);
        board.tiles[0].as_mut().unwrap().photo = Some("photo-1".into());
        assert_eq!(decode(&encode(&board)).unwrap().0, Board::starting(0));
    }

    #[test]
    fn a_quicktalkai_board_is_read() {
        let sent = json!({ "n": "Board 1", "s": "small", "t": [
            "i", "all_done", "different", "newer_than_us", 0,
            ["custom_1", "Milk", 0, 0xFF90CAF9u32, 0xe000, 1],
            ["custom_2", "granny", "call granny", 0xFFFFFFFFu32, symbols::all()[symbols::find("dog").unwrap()].material, 1, "x/y.png"],
        ]});
        let text = format!("{PREFIX}{}", to_base64(&deflate::compress_to_vec_zlib(sent.to_string().as_bytes(), 9)));
        let (board, more) = decode(&text).unwrap();
        assert!(!more);
        let show = |i: usize| board.tiles[i].as_ref().map(|t| (t.word.as_str(), t.says(), t.symbol.as_str()));
        assert_eq!(show(0), Some(("I", "I", "i")));
        assert_eq!(show(1), Some(("all done", "all done", "done")));
        assert_eq!(show(2), Some(("different", "different", "")));
        assert_eq!((show(3), show(4)), (None, None));
        assert_eq!(show(5), Some(("Milk", "Milk", "milk")));
        assert_eq!(show(6), Some(("granny", "call granny", "dog")));
        // a board of 54 keeps its first 24, and that is said
        let sent = json!({ "n": "", "s": "small", "t": vec!["want"; 54] });
        let text = format!("{PREFIX}{}", to_base64(&deflate::compress_to_vec_zlib(sent.to_string().as_bytes(), 9)));
        let (board, more) = decode(&text).unwrap();
        assert!(more && board.name == "Board" && board.tiles.len() == TILES);
    }

    #[test]
    fn what_is_not_a_board_is_refused() {
        for text in ["", "https://example.com", "QTBOARD1:", "QTBOARD1:!!!!", "QTBOARD1:AAAA", "WIFI:S:x;;"] {
            assert_eq!(decode(text), None, "{text}");
        }
        for n in 0..40u8 {
            let bytes: Vec<u8> = (0..n).map(|b| b.wrapping_mul(37)).collect();
            assert_eq!(from_base64(&to_base64(&bytes)).unwrap(), bytes);
        }
    }

    #[test]
    fn the_starting_boards_fit_a_code() {
        for i in 0..3 {
            let text = encode(&Board::starting(i));
            assert!(text.len() < 1000, "{}", text.len());
            qrcodegen::QrCode::encode_text(&text, qrcodegen::QrCodeEcc::Medium).unwrap();
        }
    }
}
