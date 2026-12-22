//! The boards: up to three, each six rows of four tiles, as QuickTalkAI keeps them
//! (lib/communication_board_data.dart there), and how they are saved.
use std::{fs, io};

use serde_json::{json, Value};

use crate::symbols;

pub const COLS: usize = 4;
pub const ROWS: usize = 6;
pub const TILES: usize = COLS * ROWS;
pub const MAX_BOARDS: usize = 3;
pub const NAME_MAX: usize = 24;
pub const WORD_MAX: usize = 40;
pub const SPOKEN_MAX: usize = 200;

/// The colours a tile can have, with their names: a colour is never told by its hue alone.
pub const COLOURS: [(&str, u32); 9] = [
    ("Yellow", 0xFFF5E6A0),
    ("Green", 0xFFC8E6A0),
    ("Blue", 0xFF90CAF9),
    ("Pink", 0xFFF8BBD0),
    ("Gray", 0xFFBDBDBD),
    ("Orange", 0xFFFFCC80),
    ("Purple", 0xFFCE93D8),
    ("Red", 0xFFEF9A9A),
    ("White", 0xFFFFFFFF),
];
pub const YELLOW: u32 = COLOURS[0].1;
pub const GREEN: u32 = COLOURS[1].1;
pub const BLUE: u32 = COLOURS[2].1;
pub const PINK: u32 = COLOURS[3].1;
pub const GRAY: u32 = COLOURS[4].1;
const ORANGE: u32 = COLOURS[5].1;
const WHITE: u32 = COLOURS[8].1;

#[derive(Clone, PartialEq, Debug)]
pub struct Tile {
    /// The starting tile it was made from (a symbol's id), or `custom_…`.
    pub id: String,
    pub word: String,
    /// What is said, when it is not the word itself.
    pub spoken: Option<String>,
    pub color: u32,
    /// A symbol's id; empty: the tile is its word alone.
    pub symbol: String,
    /// The file name of a photo beside the saved boards. It stands in place of the symbol.
    pub photo: Option<String>,
}

impl Tile {
    pub fn says(&self) -> &str {
        self.spoken.as_deref().unwrap_or(&self.word)
    }

    /// A starting tile as it was, by its id.
    pub fn starting(id: &str) -> Option<Tile> {
        STARTING.iter().flat_map(|(_, tiles)| tiles.iter()).find(|(name, _)| *name == id).map(|&(id, color)| Tile {
            id: id.into(),
            word: symbols::find(id).map_or(id, |i| symbols::all()[i].word).into(),
            spoken: None,
            color,
            symbol: id.into(),
            photo: None,
        })
    }

    fn to_json(&self) -> Value {
        json!({ "id": self.id, "word": self.word, "spoken": self.spoken, "color": self.color, "symbol": self.symbol, "photo": self.photo })
    }

    fn from_json(v: &Value) -> Option<Tile> {
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        Some(Tile {
            id: text("id")?,
            word: text("word")?,
            spoken: text("spoken").filter(|s| !s.is_empty()),
            color: v["color"].as_u64().map_or(YELLOW, |c| c as u32 | 0xFF00_0000),
            symbol: text("symbol").unwrap_or_default(),
            // a bare file name only: anything with a slash is not one of ours
            photo: text("photo").filter(|p| !p.is_empty() && !p.contains('/')),
        })
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Board {
    pub name: String,
    /// Always `TILES` of them; None is an empty place.
    pub tiles: Vec<Option<Tile>>,
}

/// What a first start shows. The words and colours of the first board are QuickTalkAI's core board
/// (people and verbs yellow, questions pink, places blue, go and stop green).
type Start = (&'static str, [(&'static str, u32); TILES]);
const STARTING: [Start; MAX_BOARDS] = [
    ("Core", [
        ("i", YELLOW), ("want", YELLOW), ("more", BLUE), ("done", PINK),
        ("you", YELLOW), ("like", YELLOW), ("help", YELLOW), ("stop", GREEN),
        ("yes", GRAY), ("no", GRAY), ("go", GREEN), ("come", YELLOW),
        ("what", PINK), ("where", PINK), ("who", PINK), ("when", PINK),
        ("look", YELLOW), ("eat", YELLOW), ("drink", YELLOW), ("play", YELLOW),
        ("give", YELLOW), ("open", BLUE), ("in", BLUE), ("out", BLUE),
    ]),
    ("Feelings", [
        ("happy", YELLOW), ("sad", BLUE), ("angry", ORANGE), ("excited", YELLOW),
        ("worried", BLUE), ("scared", BLUE), ("tired", GRAY), ("yucky", ORANGE),
        ("hungry", PINK), ("thirsty", PINK), ("hot", ORANGE), ("hurt", ORANGE),
        ("sick", ORANGE), ("medicine", WHITE), ("doctor", WHITE), ("toilet", WHITE),
        ("good", GREEN), ("bad", GRAY), ("quiet", GRAY), ("loud", GRAY),
        ("wait", YELLOW), ("hug", YELLOW), ("sleep", YELLOW), ("think", YELLOW),
    ]),
    ("Things", [
        ("water", BLUE), ("milk", BLUE), ("juice", BLUE), ("food", ORANGE),
        ("apple", ORANGE), ("banana", ORANGE), ("sandwich", ORANGE), ("pizza", ORANGE),
        ("cookie", ORANGE), ("icecream", ORANGE), ("ball", GREEN), ("music", GREEN),
        ("tv", GREEN), ("phone", GREEN), ("dog", GREEN), ("shoes", WHITE),
        ("home", PINK), ("school", PINK), ("shop", PINK), ("outside", PINK),
        ("car", GRAY), ("mom", YELLOW), ("dad", YELLOW), ("family", YELLOW),
    ]),
];

impl Board {
    /// One of the boards of a first start.
    pub fn starting(which: usize) -> Board {
        let (name, tiles) = &STARTING[which % MAX_BOARDS];
        Board { name: (*name).into(), tiles: tiles.iter().map(|(id, _)| Tile::starting(id)).collect() }
    }

    pub fn first_empty(&self) -> Option<usize> {
        self.tiles.iter().position(Option::is_none)
    }
}

/// How large the words on the tiles are.
pub const SIZES: [(&str, f32); 3] = [("Small", 0.75), ("Medium", 1.0), ("Large", 1.5)];

pub struct Book {
    revision: u64,
    base: String,
    pub boards: Vec<Board>,
    pub active: usize,
    pub size: usize,
    /// Saved boards were there and could not be read: they were set aside, not written over.
    pub set_aside: bool,
}

impl Book {
    /// The boards saved at `base`.0 and `base`.1, the newer of the two that reads; else the first
    /// start. Two files written in turn: a phone that goes off while saving keeps the last board.
    pub fn load(base: &str) -> Book {
        let mut best: Option<Book> = None;
        let mut unreadable = Vec::new();
        for slot in 0..2 {
            let path = format!("{base}.{slot}");
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => {
                    unreadable.push(path);
                    continue;
                }
            };
            match serde_json::from_slice(&bytes).ok().and_then(|v| Book::from_json(base, &v)) {
                Some(book) if best.as_ref().is_none_or(|b| book.revision > b.revision) => best = Some(book),
                Some(_) => {}
                None => unreadable.push(path),
            }
        }
        if let Some(book) = best {
            book.sweep();
            return book;
        }
        for path in &unreadable {
            let _ = fs::copy(path, format!("{path}.unread"));
        }
        Book {
            revision: 0,
            base: base.into(),
            boards: (0..MAX_BOARDS).map(Board::starting).collect(),
            active: 0,
            size: 1,
            set_aside: !unreadable.is_empty(),
        }
    }

    /// One bad tile is an empty place and one bad board is left out; the rest is kept.
    fn from_json(base: &str, v: &Value) -> Option<Book> {
        let boards: Vec<Board> = v["boards"]
            .as_array()?
            .iter()
            .filter_map(|b| {
                let mut tiles: Vec<_> = b["tiles"].as_array()?.iter().map(Tile::from_json).collect();
                tiles.resize(TILES, None);
                Some(Board { name: b["name"].as_str().unwrap_or("Board").into(), tiles })
            })
            .take(MAX_BOARDS)
            .collect();
        if boards.is_empty() {
            return None;
        }
        Some(Book {
            revision: v["revision"].as_u64()?,
            base: base.into(),
            active: (v["active"].as_u64().unwrap_or(0) as usize).min(boards.len() - 1),
            size: (v["size"].as_u64().unwrap_or(1) as usize).min(SIZES.len() - 1),
            boards,
            set_aside: false,
        })
    }

    pub fn save(&mut self) -> io::Result<()> {
        let next = self.revision + 1;
        let boards: Vec<Value> = self
            .boards
            .iter()
            .map(|b| json!({ "name": b.name, "tiles": b.tiles.iter().map(|t| t.as_ref().map(Tile::to_json)).collect::<Vec<_>>() }))
            .collect();
        let all = json!({ "revision": next, "active": self.active, "size": self.size, "boards": boards });
        fs::write(format!("{}.{}", self.base, next % 2), serde_json::to_vec(&all)?)?;
        self.revision = next;
        Ok(())
    }

    pub fn board(&self) -> &Board {
        &self.boards[self.active]
    }

    /// The path of a photo named by a tile.
    pub fn photo(&self, name: &str) -> String {
        format!("{}.{name}", self.base)
    }

    /// Keep a photo (RGBA, `symbols::SIDE` square); the name a tile holds it by.
    pub fn keep_photo(&self, rgba: &[u8], stamp: u128) -> io::Result<String> {
        let name = format!("photo-{stamp}");
        fs::write(self.photo(&name), symbols::pack(rgba))?;
        Ok(name)
    }

    /// Delete the photos no tile has any more. Only when the boards are loaded: a photo just taken
    /// belongs to a tile that is not saved yet.
    fn sweep(&self) {
        let base = std::path::Path::new(&self.base);
        let (Some(dir), Some(stem)) = (base.parent(), base.file_name().and_then(|n| n.to_str())) else { return };
        let used: Vec<String> =
            self.boards.iter().flat_map(|b| b.tiles.iter().flatten()).filter_map(|t| t.photo.as_ref()).map(|p| format!("{stem}.{p}")).collect();
        let photos = format!("{stem}.photo-");
        for file in fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with(&photos) && !used.contains(&name) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder of its own for a test's boards, gone with it.
    pub struct Dir(std::path::PathBuf);
    impl Dir {
        pub fn new(name: &str) -> Dir {
            let dir = std::env::temp_dir().join(format!("aac-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Dir(dir)
        }
        pub fn base(&self) -> String {
            self.0.join("aac").to_string_lossy().into_owned()
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_first_start_has_three_full_boards_of_different_tiles() {
        let dir = Dir::new("first");
        let book = Book::load(&dir.base());
        assert_eq!(book.boards.iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["Core", "Feelings", "Things"]);
        let mut seen = std::collections::HashSet::new();
        for tile in book.boards.iter().flat_map(|b| &b.tiles) {
            let tile = tile.as_ref().expect("a full board");
            assert!(symbols::find(&tile.symbol).is_some(), "{} has no symbol", tile.id);
            assert!(seen.insert(tile.id.clone()), "{} is there twice", tile.id);
        }
    }

    #[test]
    fn boards_come_back_as_they_were_saved() {
        let dir = Dir::new("saved");
        let mut book = Book::load(&dir.base());
        book.boards[1].tiles[3] = None;
        book.boards[2].name = "Snacks".into();
        let tile = book.boards[0].tiles[0].as_mut().unwrap();
        tile.word = "me".into();
        tile.spoken = Some("it is me".into());
        tile.color = PINK;
        (book.active, book.size) = (2, 0);
        book.save().unwrap();
        book.boards.remove(1);
        book.active = 1;
        book.save().unwrap();
        let again = Book::load(&dir.base());
        assert_eq!((again.boards, again.active, again.size), (book.boards.clone(), 1, 0));
        // the newer file is lost: the one before it is read
        fs::write(format!("{}.0", dir.base()), b"{").unwrap();
        assert_eq!(Book::load(&dir.base()).boards.len(), 3);
    }

    #[test]
    fn boards_that_cannot_be_read_are_set_aside_and_one_bad_tile_is_only_a_gap() {
        let dir = Dir::new("broken");
        fs::write(format!("{}.1", dir.base()), b"not boards").unwrap();
        let book = Book::load(&dir.base());
        assert!(book.set_aside && book.boards.len() == 3);
        assert_eq!(fs::read(format!("{}.1.unread", dir.base())).unwrap(), b"not boards");
        let v = json!({ "revision": 4, "active": 9, "boards": [
            { "name": "A", "tiles": [{ "id": "x" }, { "id": "want", "word": "want", "photo": "../secret" }] }, 7 ] });
        let book = Book::from_json("b", &v).unwrap();
        assert_eq!((book.boards.len(), book.active, book.boards[0].tiles.len()), (1, 0, TILES));
        assert!(book.boards[0].tiles[0].is_none());
        assert_eq!(book.boards[0].tiles[1].as_ref().unwrap().photo, None);
    }

    #[test]
    fn a_photo_goes_once_no_tile_has_it() {
        let dir = Dir::new("photos");
        let mut book = Book::load(&dir.base());
        let rgba = vec![90u8; symbols::SIDE * symbols::SIDE * 4];
        let (kept, left) = (book.keep_photo(&rgba, 1).unwrap(), book.keep_photo(&rgba, 2).unwrap());
        book.boards[0].tiles[0].as_mut().unwrap().photo = Some(kept.clone());
        book.save().unwrap();
        let book = Book::load(&dir.base());
        assert_eq!(symbols::unpack(&fs::read(book.photo(&kept)).unwrap()).unwrap(), rgba);
        assert!(fs::metadata(book.photo(&left)).is_err());
    }
}
