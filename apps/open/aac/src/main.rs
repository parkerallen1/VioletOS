//! AAC: boards of tiles that speak, for a person who does not (augmentative and alternative
//! communication). Up to three boards, chosen along the top; a tile says its word when touched, and
//! with the pencil on it is changed instead: its words, what it says, its colour, its symbol or
//! photo. The board building is QuickTalkAI's, and a board goes between the two by a QR code.
mod board;
mod camera;
mod share;
mod symbols;
mod voice;

use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use board::{Board, Book, Tile, COLOURS, COLS, MAX_BOARDS, NAME_MAX, ROWS, SIZES, SPOKEN_MAX, TILES, WORD_MAX};
use camera::{Eye, Seen};
use symbols::{Gallery, Picture};
use violet::faceplate::{self as fp, parts, scroll, studio as st, Style, Typography};
use violet::keyboard::{self, Key, Keyboard};
use violet::{device, Canvas, Color, Fonts, Rect, Screen};
use voice::Voice;

const BASE: &str = "/data/aac";
const W: f32 = 360.0;
const H: f32 = 800.0;
/// Everything stands this far in from the sides.
const X: f32 = 12.0;
const FULL: f32 = W - 2.0 * X;
/// The keys along the top and their side.
const HEAD: f32 = 42.0;
const ROUND: f32 = 44.0;
const TABS: f32 = 94.0;
const TABS_H: f32 = 44.0;
const GRID: f32 = 146.0;
const GRID_FOOT: f32 = 776.0;
const GAP: f32 = 6.0;
const CELL_W: f32 = (FULL - (COLS as f32 - 1.0) * GAP) / COLS as f32;
const CELL_H: f32 = (GRID_FOOT - GRID - (ROWS as f32 - 1.0) * GAP) / ROWS as f32;
/// The keys at the foot of a page.
const FOOT_H: f32 = 56.0;
const FOOT: f32 = H - 24.0 - FOOT_H;
/// The page that changes a tile.
const FIELD_H: f32 = 54.0;
const COLOUR_Y: f32 = 246.0;
const BANK: f32 = 324.0;
const BANK_COLS: usize = 6;
const BANK_CELL: f32 = FULL / BANK_COLS as f32;
/// On a tile, whatever the look of the system: the colours are light ones.
const BLACK: Color = 0xFF000000;
const NOTICE: Duration = Duration::from_millis(4000);

/// The look's own colours.
struct Paint {
    ground: Color,
    tile: Color,
    pressed: Color,
    ink: Color,
    soft: Color,
    key: Color,
    key_pressed: Color,
    on_key: Color,
}

fn paint() -> Paint {
    if st::on() {
        return Paint { ground: st::GROUND, tile: st::TILE, pressed: st::CHOSEN, ink: st::INK, soft: 0xFF5C5C5C, key: st::KEY, key_pressed: st::KEY_PRESSED, on_key: st::ON_KEY };
    }
    let g = fp::g();
    let b = fp::b();
    Paint { ground: g.chassis | BLACK, tile: b.key, pressed: b.key_pressed, ink: g.ink_1, soft: g.ink_2, key: b.strong, key_pressed: b.strong_pressed, on_key: b.on_strong }
}

fn style(size: f32) -> Style {
    Style { size, line: (size * 1.3).round(), ..fp::t().body }
}

fn bold(size: f32) -> Style {
    Style { weight: 500, ..style(size) }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Field {
    Word,
    Spoken,
    Name,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Press {
    Back,
    Share,
    Edit,
    Settings,
    Tab(usize),
    AddBoard,
    Slot(usize),
    Field(Field),
    Colour(usize),
    /// A symbol of the bank; None: the word alone.
    Symbol(Option<usize>),
    Hear,
    Photo,
    DropPhoto,
    Save,
    Remove,
    Reset,
    Delete,
    Yes,
    No,
    Size(usize),
    Scan,
    NewBoard,
    Snap,
}

/// The tile being changed, before it is saved.
#[derive(Clone)]
struct Draft {
    slot: usize,
    old: Option<Tile>,
    tile: Tile,
    spoken: String,
    /// A symbol was chosen by hand: the word no longer chooses one as it is typed.
    chosen: bool,
}

enum Page {
    Boards,
    Tile(Draft),
    /// A board's name, and the key that deletes it.
    Board(usize, String),
    /// A new board: read from another phone, or begun here.
    New,
    Settings,
    Share(Option<qrcodegen::QrCode>, bool),
    /// The camera; with a draft, for that tile's photo, else for a board's code.
    Camera(Box<Option<Draft>>),
}

/// A finger that is down.
struct Down {
    x: f32,
    y: f32,
    on: Option<Press>,
    moved: bool,
    bank: bool,
}

struct App {
    fonts: Typography,
    legacy: Fonts,
    gallery: Gallery,
    book: Book,
    voice: Voice,
    page: Page,
    editing: bool,
    /// The board that is asked about before it is deleted.
    asking: Option<usize>,
    spoken: Option<usize>,
    field: Option<Field>,
    keys: Keyboard,
    keys_up: bool,
    on_keys: bool,
    hits: Vec<(Press, Rect)>,
    down: Option<Down>,
    fading: parts::Fading<Press>,
    flow: scroll::Scroller,
    stamp: u64,
    notice: Option<(String, Instant)>,
    eye: Option<Eye>,
    view: Option<Vec<u32>>,
    blind: bool,
}

fn bank_rows() -> usize {
    // (the first cell is "no symbol")
    (symbols::all().len() + 1).div_ceil(BANK_COLS)
}

impl App {
    fn new(book: Book) -> Self {
        let notice = book.set_aside.then(|| ("Saved boards could not be read".to_string(), Instant::now()));
        App {
            fonts: Typography::load(),
            legacy: Fonts::faceplate(),
            gallery: Gallery::default(),
            book,
            voice: Voice::start(),
            page: Page::Boards,
            editing: false,
            asking: None,
            spoken: None,
            field: None,
            keys: Keyboard::with_action("done"),
            keys_up: false,
            on_keys: false,
            hits: Vec::new(),
            down: None,
            fading: parts::Fading::default(),
            flow: scroll::Scroller::new(1.0, 0.0),
            stamp: 0,
            notice,
            eye: None,
            view: None,
            blind: false,
        }
    }

    fn tell(&mut self, words: impl Into<String>) {
        self.notice = Some((words.into(), Instant::now()));
    }

    fn save(&mut self) {
        if let Err(e) = self.book.save() {
            println!("aac: could not save: {e}");
            self.tell("Couldn’t save this change");
        }
    }

    // ------------------------------------------------------------ drawing

    /// A part that can be touched: where it is, and how much of its press shows now.
    fn hit(&mut self, press: Press, x: f32, y: f32, w: f32, h: f32) -> f32 {
        self.hits.push((press, st::rect(x, y, w, h)));
        self.fading.tone(press)
    }

    fn round_key(&mut self, cv: &mut Canvas, press: Press, icon: &str, x: f32, on: bool) {
        let p = paint();
        let tone = self.hit(press, x, HEAD, ROUND, ROUND);
        let (fill, ink) = if on { (st::pressed_fill(p.key, p.key_pressed, tone), p.on_key) } else { (st::pressed_fill(p.tile, p.pressed, tone), p.ink) };
        cv.circle((x + ROUND / 2.0) * fp::SCALE, (HEAD + ROUND / 2.0) * fp::SCALE, ROUND / 2.0 * fp::SCALE, fill);
        fp::icon(cv, icon, x + (ROUND - 18.0) / 2.0, HEAD + (ROUND - 18.0) / 2.0, 18.0, ink);
    }

    fn key(&mut self, cv: &mut Canvas, press: Press, word: &str, (x, y, w, h): (f32, f32, f32, f32), dark: bool) {
        let p = paint();
        let tone = self.hit(press, x, y, w, h);
        let (fill, ink) = if dark { (st::pressed_fill(p.key, p.key_pressed, tone), p.on_key) } else { (st::pressed_fill(p.tile, p.pressed, tone), p.ink) };
        cv.round_rect(st::rect(x, y, w, h), (h / 2.0).min(st::KEY_RADIUS) * fp::SCALE, fill);
        let s = bold(15.0);
        self.fonts.label_mid(cv, s, &self.fonts.fit(s, word, w - 12.0), x, x + w, y + (h - s.line) / 2.0, ink);
    }

    /// A page's name between its keys.
    fn name(&self, cv: &mut Canvas, words: &str) {
        let s = bold(17.0);
        self.fonts.label_mid(cv, s, &self.fonts.fit(s, words, W - 2.0 * (X + ROUND + 8.0)), 0.0, W, HEAD + (ROUND - s.line) / 2.0, paint().ink);
    }

    /// A tile, wherever it stands: its colour, its picture, its word under it.
    fn tile(&self, cv: &mut Canvas, tile: &Tile, (x, y, w, h): (f32, f32, f32, f32), speaking: bool, tone: f32) {
        let r = st::rect(x, y, w, h);
        let fill = violet::mix(tile.color, BLACK, 0.14 * tone);
        // a thin line round it: a white tile on a white page is still a tile
        cv.round_rect(r, 14.0 * fp::SCALE, if speaking { paint().ink } else { violet::mix(tile.color, BLACK, 0.18) });
        let line = if speaking { 6 } else { 2 };
        cv.round_rect(r.inset(line), 14.0 * fp::SCALE - line as f32, fill);
        let picture = tile.photo.as_ref().map(|p| Picture::Photo(self.book.photo(p)));
        let symbol = symbols::find(&tile.symbol).map(Picture::Symbol);
        let room = w - 10.0;
        let base = 14.0 * SIZES[self.book.size].1;
        // the word is made smaller until it fits, then cut
        let mut size = if picture.is_none() && symbol.is_none() { base * 1.4 } else { base };
        while size > 9.0 && self.fonts.width(bold(size), &tile.word) > room {
            size -= 0.5;
        }
        let s = bold(size);
        let word = self.fonts.fit(s, &tile.word, room);
        // (the pictures of a board stand in one line whatever size each word came to)
        let under = bold(base).line;
        let side = (w - 16.0).min(h - under - 12.0);
        let at = (fp::px(x + (w - side) / 2.0), fp::px(y + 6.0));
        let drawn = [picture, symbol].into_iter().flatten().any(|p| self.gallery.draw(cv, &p, at.0, at.1, fp::px(side)));
        let top = if drawn { y + h - under - 3.0 + (under - s.line) / 2.0 } else { y + (h - s.line) / 2.0 };
        self.fonts.label_mid(cv, s, &word, x, x + w, top, BLACK);
    }

    fn draw(&mut self, cv: &mut Canvas) {
        self.fading.see(self.down.as_ref().filter(|d| !d.moved).and_then(|d| d.on));
        self.hits.clear();
        let p = paint();
        let all = cv.bounds();
        cv.fill(all, p.ground);
        // (the page is lent out while it is drawn)
        let page = std::mem::replace(&mut self.page, Page::Boards);
        match &page {
            Page::Boards => self.draw_boards(cv),
            Page::Tile(draft) => self.draw_tile_page(cv, draft),
            Page::Board(index, name) => self.draw_board_page(cv, *index, name),
            Page::New => self.draw_new(cv),
            Page::Settings => self.draw_settings(cv),
            Page::Share(code, photos) => self.draw_share(cv, code.as_ref(), *photos),
            Page::Camera(draft) => self.draw_camera(cv, draft.is_some()),
        }
        self.page = page;
        if self.field.is_some() || self.keys.moving() {
            self.keys.draw(cv, &self.legacy);
        } else {
            fp::home_indicator(cv);
        }
        if let Some(index) = self.asking {
            self.draw_question(cv, index);
        }
        if let Some((words, _)) = &self.notice {
            let s = bold(14.0);
            let words = self.fonts.fit(s, words, FULL - 32.0);
            let w = self.fonts.width(s, &words) + 32.0;
            cv.round_rect(st::rect((W - w) / 2.0, HEAD, w, ROUND), ROUND / 2.0 * fp::SCALE, p.key);
            self.fonts.label_mid(cv, s, &words, 0.0, W, HEAD + (ROUND - s.line) / 2.0, p.on_key);
        }
    }

    fn draw_boards(&mut self, cv: &mut Canvas) {
        let p = paint();
        let s = bold(17.0);
        let title = if self.editing { "Tap a tile to edit" } else { "AAC" };
        self.fonts.label(cv, s, title, X + 6.0, HEAD + (ROUND - s.line) / 2.0, p.ink);
        self.round_key(cv, Press::Share, "qr", W - X - 3.0 * ROUND - 16.0, false);
        self.round_key(cv, Press::Edit, if self.editing { "check" } else { "edit" }, W - X - 2.0 * ROUND - 8.0, self.editing);
        self.round_key(cv, Press::Settings, "sliders", W - X - ROUND, false);

        // the boards along the top
        let count = self.book.boards.len();
        let plus = if count < MAX_BOARDS { TABS_H + GAP } else { 0.0 };
        let w = (FULL - plus - (count as f32 - 1.0) * GAP) / count as f32;
        for i in 0..count {
            let x = X + i as f32 * (w + GAP);
            let tone = self.hit(Press::Tab(i), x, TABS, w, TABS_H);
            let on = i == self.book.active;
            let (fill, ink) = if on { (st::pressed_fill(p.key, p.key_pressed, tone), p.on_key) } else { (st::pressed_fill(p.tile, p.pressed, tone), p.ink) };
            cv.round_rect(st::rect(x, TABS, w, TABS_H), 14.0 * fp::SCALE, fill);
            // with the pencil on, the board in use shows that its name can be changed too
            let mark = if on && self.editing { 18.0 } else { 0.0 };
            let s = bold(14.0);
            let words = self.fonts.fit(s, &self.book.boards[i].name, w - 16.0 - mark);
            let from = x + (w - self.fonts.width(s, &words) - mark) / 2.0;
            self.fonts.label(cv, s, &words, from, TABS + (TABS_H - s.line) / 2.0, ink);
            if mark > 0.0 {
                fp::icon(cv, "edit", from + self.fonts.width(s, &words) + 6.0, TABS + (TABS_H - 12.0) / 2.0, 12.0, ink);
            }
        }
        if plus > 0.0 {
            let x = W - X - TABS_H;
            let tone = self.hit(Press::AddBoard, x, TABS, TABS_H, TABS_H);
            cv.round_rect(st::rect(x, TABS, TABS_H, TABS_H), 14.0 * fp::SCALE, st::pressed_fill(p.tile, p.pressed, tone));
            fp::icon(cv, "plus", x + 13.0, TABS + 13.0, 18.0, p.ink);
        }

        let first = self.book.board().first_empty();
        for slot in 0..TILES {
            let (x, y) = (X + (slot % COLS) as f32 * (CELL_W + GAP), GRID + (slot / COLS) as f32 * (CELL_H + GAP));
            let cell = (x, y, CELL_W, CELL_H);
            if let Some(tile) = &self.book.board().tiles[slot] {
                let tone = self.fading.tone(Press::Slot(slot));
                self.tile(cv, tile, cell, self.spoken == Some(slot) && self.voice.speaking(), tone);
                self.hit(Press::Slot(slot), x, y, CELL_W, CELL_H);
                continue;
            }
            // an empty place can be filled: each of them with the pencil on, else the first
            let offered = self.editing || first == Some(slot);
            let tone = if offered { self.hit(Press::Slot(slot), x, y, CELL_W, CELL_H) } else { 0.0 };
            cv.round_rect(st::rect(x, y, CELL_W, CELL_H), 14.0 * fp::SCALE, st::pressed_fill(p.tile, p.pressed, tone));
            if offered {
                fp::icon(cv, "plus", x + (CELL_W - 18.0) / 2.0, y + CELL_H / 2.0 - 22.0, 18.0, p.soft);
                self.fonts.label_mid(cv, bold(12.0), "Add tile", x, x + CELL_W, y + CELL_H / 2.0 + 4.0, p.soft);
            }
        }
    }

    fn draw_field(&mut self, cv: &mut Canvas, field: Field, label: &str, text: &str, hint: &str, (x, y, w): (f32, f32, f32)) {
        let p = paint();
        let tone = self.hit(Press::Field(field), x, y, w, FIELD_H);
        let r = st::rect(x, y, w, FIELD_H);
        let on = self.field == Some(field);
        if on {
            cv.round_rect(r, 14.0 * fp::SCALE, p.ink);
        }
        cv.round_rect(if on { r.inset(3) } else { r }, 13.0 * fp::SCALE, st::pressed_fill(p.tile, p.pressed, tone));
        self.fonts.label(cv, style(11.0), label, x + 14.0, y + 8.0, p.soft);
        let s = style(16.0);
        let room = w - 30.0;
        // the end of a long text is what is being typed: it is what shows
        let mut shown = text;
        while self.fonts.width(s, shown) > room {
            let mut rest = shown.chars();
            rest.next();
            shown = rest.as_str();
        }
        let top = y + 25.0;
        if text.is_empty() {
            self.fonts.label(cv, s, &self.fonts.fit(s, hint, room), x + 14.0, top, p.soft);
        } else {
            self.fonts.label(cv, s, shown, x + 14.0, top, p.ink);
        }
        if on {
            let at = if text.is_empty() { 0.0 } else { self.fonts.width(s, shown) + 1.0 };
            cv.fill(st::rect(x + 14.0 + at, top + 1.0, 1.5, 19.0), p.ink);
        }
    }

    fn draw_tile_page(&mut self, cv: &mut Canvas, draft: &Draft) {
        let p = paint();
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.round_key(cv, Press::Hear, "volume", W - X - ROUND, false);
        self.name(cv, if draft.old.is_some() { "Edit tile" } else { "Add tile" });

        // the tile as it will be, and its two texts beside it
        let (px, fx) = (X, X + CELL_W + 12.0);
        self.tile(cv, &draft.tile, (px, TABS + 2.0, CELL_W, CELL_H), false, 0.0);
        let photo = draft.tile.photo.is_some();
        let (press, word) = if photo { (Press::DropPhoto, "No photo") } else { (Press::Photo, "Photo") };
        self.key(cv, press, word, (px, TABS + CELL_H + 10.0, CELL_W, 34.0), false);
        self.draw_field(cv, Field::Word, "Display text", &draft.tile.word, "The word on the tile", (fx, TABS + 2.0, W - X - fx));
        self.draw_field(cv, Field::Spoken, "Spoken text", &draft.spoken, "Same as the display text", (fx, TABS + FIELD_H + 10.0, W - X - fx));

        let colour = COLOURS.iter().position(|c| c.1 == draft.tile.color);
        let s = style(13.0);
        self.fonts.label(cv, s, &format!("Color: {}", colour.map_or("its own", |i| COLOURS[i].0)), X + 2.0, COLOUR_Y, p.soft);
        let step = FULL / COLOURS.len() as f32;
        for (i, (_, c)) in COLOURS.iter().enumerate() {
            let x = X + i as f32 * step;
            self.hit(Press::Colour(i), x, COLOUR_Y + 18.0, step, 40.0);
            let r = st::rect(x + 1.0, COLOUR_Y + 21.0, step - 3.0, step - 3.0);
            let on = colour == Some(i);
            cv.round_rect(r, 10.0 * fp::SCALE, if on { p.ink } else { violet::mix(*c, BLACK, 0.3) });
            cv.round_rect(r.inset(if on { 5 } else { 2 }), 8.0 * fp::SCALE, *c);
            if on {
                fp::icon(cv, "check", x + (step - 16.0) / 2.0 - 0.5, COLOUR_Y + 21.0 + (step - 19.0) / 2.0, 16.0, BLACK);
            }
        }

        // the bank of symbols, under its name and over the keys
        let chosen = symbols::find(&draft.tile.symbol);
        let named = chosen.map_or("none, the word alone".to_string(), |i| symbols::all()[i].word.to_string());
        self.fonts.label(cv, s, &format!("Symbol: {named}"), X + 2.0, BANK - 21.0, p.soft);
        let view = FOOT - 8.0 - BANK;
        let clip = cv.clip();
        let window = st::rect(X, BANK, FULL, view);
        cv.set_clip(clip.intersect(window));
        let off = fp::snap(self.flow.shown());
        for i in 0..=symbols::all().len() {
            let (x, y) = (X + (i % BANK_COLS) as f32 * BANK_CELL, BANK + (i / BANK_COLS) as f32 * BANK_CELL - off);
            let r = st::rect(x + 2.0, y + 2.0, BANK_CELL - 4.0, BANK_CELL - 4.0);
            if !r.touches(window) {
                continue;
            }
            let symbol = i.checked_sub(1);
            let press = Press::Symbol(symbol);
            self.hits.push((press, r.intersect(window)));
            // (symbols are drawn in black lines: they stand on white whatever the look)
            let on = symbol == chosen;
            cv.round_rect(r, 10.0 * fp::SCALE, if on { p.ink } else { 0xFFD8D8D8 });
            cv.round_rect(r.inset(if on { 5 } else { 2 }), 8.0 * fp::SCALE, violet::mix(0xFFFFFFFF, BLACK, 0.12 * self.fading.tone(press)));
            match symbol {
                Some(index) => {
                    self.gallery.draw(cv, &Picture::Symbol(index), r.x0 + 10, r.y0 + 10, r.width() - 20);
                }
                None => self.fonts.label_mid(cv, bold(12.0), "None", x, x + BANK_CELL, y + (BANK_CELL - 16.0) / 2.0, BLACK),
            }
        }
        cv.set_clip(clip);

        let starting = draft.old.as_ref().is_some_and(|t| Tile::starting(&t.id).is_some());
        let mut keys = Vec::new();
        if draft.old.is_some() {
            keys.push((Press::Remove, "Remove"));
        }
        if starting {
            keys.push((Press::Reset, "Reset"));
        }
        keys.push((Press::Save, "Save"));
        self.foot_keys(cv, &keys);
    }

    /// The keys at a page's foot, the last of them the one that does it.
    fn foot_keys(&mut self, cv: &mut Canvas, keys: &[(Press, &str)]) {
        let w = (FULL - (keys.len() as f32 - 1.0) * GAP) / keys.len() as f32;
        for (i, (press, word)) in keys.iter().enumerate() {
            self.key(cv, *press, word, (X + i as f32 * (w + GAP), FOOT, w, FOOT_H), i + 1 == keys.len());
        }
    }

    /// Lines of plain text; where they end.
    fn words(&self, cv: &mut Canvas, text: &str, mut y: f32) -> f32 {
        let s = style(14.0);
        for line in parts::wrap(&self.fonts, s, text, FULL - 12.0) {
            self.fonts.label(cv, s, &line, X + 6.0, y, paint().soft);
            y += s.line + 2.0;
        }
        y
    }

    fn draw_board_page(&mut self, cv: &mut Canvas, index: usize, name: &str) {
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.name(cv, "Edit board");
        self.draw_field(cv, Field::Name, "Board name", name, &format!("Board {}", index + 1), (X, TABS + 2.0, FULL));
        let mut y = TABS + FIELD_H + 14.0;
        self.key(cv, Press::Save, "Save", (X, y, FULL, FOOT_H), true);
        if self.book.boards.len() > 1 {
            y += FOOT_H + GAP;
            self.key(cv, Press::Delete, "Delete board", (X, y, FULL, FOOT_H), false);
        }
    }

    fn draw_new(&mut self, cv: &mut Canvas) {
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.name(cv, "New board");
        self.key(cv, Press::NewBoard, "Start a new board", (X, TABS + 2.0, FULL, FOOT_H), true);
        self.key(cv, Press::Scan, "Scan another device’s board", (X, TABS + 8.0 + FOOT_H, FULL, FOOT_H), false);
        self.words(cv, "A new board starts with the core words. Change any tile with the pencil.", TABS + 2.0 * FOOT_H + 24.0);
    }

    fn draw_settings(&mut self, cv: &mut Canvas) {
        let p = paint();
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.name(cv, "Board settings");
        self.fonts.label(cv, style(13.0), "Word size", X + 6.0, TABS + 2.0, p.soft);
        let w = (FULL - 2.0 * GAP) / 3.0;
        for (i, (word, _)) in SIZES.iter().enumerate() {
            let on = i == self.book.size;
            self.key(cv, Press::Size(i), word, (X + i as f32 * (w + GAP), TABS + 24.0, w, FOOT_H), on);
        }
        let y = self.words(
            cv,
            "Symbols: Mulberry Symbols, © 2018–2026 Steve Lee, licensed CC BY-SA 4.0 (creativecommons.org/licenses/by-sa/4.0), drawn smaller here.",
            TABS + 108.0,
        );
        self.words(cv, "Voice: flite-rs, with speech data from Carnegie Mellon University and the University of Edinburgh. It runs on this phone. Nothing you say is sent anywhere.", y + 12.0);
    }

    fn draw_share(&mut self, cv: &mut Canvas, code: Option<&qrcodegen::QrCode>, photos: bool) {
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.name(cv, &format!("Share {}", self.book.board().name));
        let Some(code) = code else {
            self.words(cv, "This board has too much text for one code. Make some of its spoken texts shorter.", TABS + 8.0);
            return;
        };
        // a reader needs four light cells round the code, whatever the look
        let cells = code.size() + 8;
        let cell = (fp::px(FULL) / cells).max(1);
        let side = cell * cells;
        let (x0, y0) = ((cv.w as i32 - side) / 2, fp::px(TABS + 2.0));
        cv.fill(Rect::new(x0, y0, x0 + side, y0 + side), 0xFFFFFFFF);
        for y in 0..code.size() {
            for x in 0..code.size() {
                if code.get_module(x, y) {
                    let (left, top) = (x0 + (x + 4) * cell, y0 + (y + 4) * cell);
                    cv.fill(Rect::new(left, top, left + cell, top + cell), BLACK);
                }
            }
        }
        let y = self.words(cv, "On another phone with AAC, tap + beside the boards, then “Scan another device’s board”. In QuickTalk AI, open Communication Board and tap Add Board.", TABS + side as f32 / fp::SCALE + 14.0);
        if photos {
            self.words(cv, "Photos stay on this phone. Those tiles go with their symbol.", y + 8.0);
        }
    }

    fn draw_camera(&mut self, cv: &mut Canvas, photo: bool) {
        self.round_key(cv, Press::Back, "chevron-left", X, false);
        self.name(cv, if photo { "Tile photo" } else { "Scan a board" });
        let side = camera::VIEW as i32;
        let (x0, y0) = ((cv.w as i32 - side) / 2, fp::px(TABS + 8.0));
        cv.fill(Rect::new(x0, y0, x0 + side, y0 + side), paint().tile);
        if let Some(view) = &self.view {
            for row in 0..side as usize {
                let at = (y0 as usize + row) * cv.w + x0 as usize;
                cv.px[at..at + side as usize].copy_from_slice(&view[row * side as usize..][..side as usize]);
            }
        }
        let words = if self.blind {
            "The camera isn’t available."
        } else if photo {
            "Fill the square with what the tile is about."
        } else {
            "Point the camera at the code on the other device."
        };
        self.words(cv, words, TABS + 8.0 + side as f32 / fp::SCALE + 14.0);
        if photo && self.view.is_some() {
            self.foot_keys(cv, &[(Press::Snap, "Take photo")]);
        }
    }

    fn draw_question(&mut self, cv: &mut Canvas, index: usize) {
        let p = paint();
        let all = cv.bounds();
        for y in all.y0..all.y1 {
            cv.blend_span8(y, all.x0, all.x1, BLACK, 110);
        }
        self.hits.clear();
        let top = 300.0;
        cv.round_rect(st::rect(X, top, FULL, 168.0), st::ROW_RADIUS * fp::SCALE, p.ground);
        let s = bold(17.0);
        let words = self.fonts.fit(s, &format!("Delete {}?", self.book.boards[index].name), FULL - 32.0);
        self.fonts.label_mid(cv, s, &words, 0.0, W, top + 24.0, p.ink);
        self.fonts.label_mid(cv, style(14.0), "Its tiles go with it. This cannot be undone.", 0.0, W, top + 54.0, p.soft);
        let w = (FULL - 24.0 - GAP) / 2.0;
        self.key(cv, Press::No, "Keep", (X + 12.0, top + 100.0, w, FOOT_H), false);
        self.key(cv, Press::Yes, "Delete", (X + 12.0 + w + GAP, top + 100.0, w, FOOT_H), true);
    }

    // ------------------------------------------------------------ what a key does

    fn open(&mut self, page: Page) {
        self.field = None;
        self.notice = None;
        self.eye = None;
        self.view = None;
        self.blind = false;
        self.page = page;
    }

    fn edit(&mut self, slot: usize) {
        let old = self.book.board().tiles[slot].clone();
        let tile = old.clone().unwrap_or_else(|| Tile {
            id: format!("custom_{}", stamp()),
            word: String::new(),
            spoken: None,
            color: board::YELLOW,
            symbol: String::new(),
            photo: None,
        });
        self.voice.stop();
        self.flow = scroll::Scroller::new(1.0, 0.0);
        self.flow.resize(FOOT - 8.0 - BANK, bank_rows() as f32 * BANK_CELL - (FOOT - 8.0 - BANK));
        let new = old.is_none();
        self.open(Page::Tile(Draft { slot, spoken: tile.spoken.clone().unwrap_or_default(), chosen: !new, old, tile }));
        if new {
            // a new tile has no word yet: that is what is wanted first
            self.field = Some(Field::Word);
        }
    }

    fn put(&mut self, slot: usize, tile: Option<Tile>) {
        let active = self.book.active;
        self.book.boards[active].tiles[slot] = tile;
        self.open(Page::Boards);
        self.save();
    }

    fn look(&mut self, codes: bool, draft: Option<Draft>) {
        self.open(Page::Camera(Box::new(draft)));
        self.eye = Some(Eye::open(codes));
    }

    fn back(&mut self) {
        let page = std::mem::replace(&mut self.page, Page::Boards);
        self.open(match page {
            Page::Camera(draft) => draft.map_or(Page::New, Page::Tile),
            _ => Page::Boards,
        });
    }

    fn act(&mut self, press: Press) {
        match press {
            Press::Back => self.back(),
            Press::Share => {
                self.editing = false;
                let text = share::encode(self.book.board());
                // (a long code has smaller cells: it is given less to spare for damage)
                let level = if text.len() < 1000 { qrcodegen::QrCodeEcc::Medium } else { qrcodegen::QrCodeEcc::Low };
                let code = (text.len() <= share::LONGEST).then(|| qrcodegen::QrCode::encode_text(&text, level).ok()).flatten();
                let photos = self.book.board().tiles.iter().flatten().any(|t| t.photo.is_some());
                self.open(Page::Share(code, photos));
            }
            Press::Edit => self.editing = !self.editing,
            Press::Settings => self.open(Page::Settings),
            Press::Tab(i) if i == self.book.active && self.editing => {
                let name = self.book.boards[i].name.clone();
                self.open(Page::Board(i, name));
            }
            Press::Tab(i) => {
                self.book.active = i;
                self.spoken = None;
                self.save();
            }
            Press::AddBoard => self.open(Page::New),
            Press::NewBoard => {
                let mut board = Board::starting(0);
                board.name = format!("Board {}", self.book.boards.len() + 1);
                self.add(board);
            }
            Press::Scan => self.look(true, None),
            Press::Slot(slot) => match &self.book.board().tiles[slot] {
                Some(tile) if !self.editing => {
                    self.voice.say(tile.says());
                    self.spoken = Some(slot);
                }
                _ => self.edit(slot),
            },
            Press::Field(field) => self.field = Some(field),
            Press::Size(i) => {
                self.book.size = i;
                self.save();
            }
            Press::Delete => {
                if let Page::Board(i, _) = self.page {
                    self.field = None;
                    self.asking = Some(i);
                }
            }
            Press::No => self.asking = None,
            Press::Yes => {
                if let Some(i) = self.asking.take().filter(|_| self.book.boards.len() > 1) {
                    self.book.boards.remove(i);
                    self.book.active = self.book.active.min(self.book.boards.len() - 1);
                    self.spoken = None;
                    self.open(Page::Boards);
                    self.save();
                }
            }
            Press::Snap => {
                let (Some(view), Page::Camera(draft)) = (self.view.take(), &mut self.page) else { return };
                let Some(mut draft) = draft.take() else { return };
                let kept = self.book.keep_photo(&camera::photo(&view), stamp());
                let failed = kept.is_err();
                if let Ok(name) = kept {
                    draft.tile.photo = Some(name);
                }
                self.open(Page::Tile(draft));
                if failed {
                    self.tell("Couldn’t save the photo");
                }
            }
            Press::Save => match &self.page {
                Page::Tile(draft) => {
                    let mut tile = draft.tile.clone();
                    let slot = draft.slot;
                    tile.word = tile.word.trim().into();
                    tile.spoken = Some(draft.spoken.trim().to_string()).filter(|s| !s.is_empty());
                    if tile.word.is_empty() {
                        self.tell("Type the display text first");
                        self.field = Some(Field::Word);
                        return;
                    }
                    self.put(slot, Some(tile));
                }
                Page::Board(i, name) => {
                    let (i, name) = (*i, name.trim().to_string());
                    self.book.boards[i].name = if name.is_empty() { format!("Board {}", i + 1) } else { name };
                    self.open(Page::Boards);
                    self.save();
                }
                _ => {}
            },
            _ => self.act_on_draft(press),
        }
    }

    fn act_on_draft(&mut self, press: Press) {
        let Page::Tile(draft) = &mut self.page else { return };
        match press {
            Press::Colour(i) => draft.tile.color = COLOURS[i].1,
            Press::Symbol(symbol) => {
                draft.chosen = true;
                draft.tile.symbol = symbol.map_or("", |i| symbols::all()[i].id).into();
                // choosing a symbol means showing it, not keeping it behind a photo
                draft.tile.photo = None;
            }
            Press::DropPhoto => draft.tile.photo = None,
            Press::Hear => {
                let words = if draft.spoken.trim().is_empty() { &draft.tile.word } else { &draft.spoken };
                self.voice.say(words);
            }
            Press::Photo => {
                let draft = draft.clone();
                self.look(false, Some(draft));
            }
            Press::Remove => {
                let slot = draft.slot;
                self.put(slot, None);
            }
            Press::Reset => {
                let (slot, tile) = (draft.slot, Tile::starting(&draft.tile.id));
                self.put(slot, tile);
            }
            _ => {}
        }
    }

    fn add(&mut self, board: Board) {
        self.open(Page::Boards);
        if self.book.boards.len() >= MAX_BOARDS {
            self.tell("There are three boards already");
            return;
        }
        self.book.boards.push(board);
        self.book.active = self.book.boards.len() - 1;
        self.spoken = None;
        self.save();
    }

    fn input(&mut self, key: Key) {
        let Some(field) = self.field else { return };
        if key == Key::Go {
            self.field = None;
            return;
        }
        match (&mut self.page, field) {
            (Page::Tile(draft), Field::Word) => {
                self.keys.press(key, &mut draft.tile.word, WORD_MAX);
                if !draft.chosen {
                    draft.tile.symbol = symbols::for_word(&draft.tile.word).map_or("", |i| symbols::all()[i].id).into();
                }
            }
            (Page::Tile(draft), Field::Spoken) => {
                self.keys.press(key, &mut draft.spoken, SPOKEN_MAX);
            }
            (Page::Board(_, name), Field::Name) => {
                self.keys.press(key, name, NAME_MAX);
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ touch and time

    fn typed(&self) -> String {
        match (&self.page, self.field) {
            (Page::Tile(draft), Some(Field::Word)) => draft.tile.word.clone(),
            (Page::Tile(draft), Some(Field::Spoken)) => draft.spoken.clone(),
            (Page::Board(_, name), Some(Field::Name)) => name.clone(),
            _ => String::new(),
        }
    }

    fn touch(&mut self, kind: u16, px: i32, py: i32) {
        use device::{TOUCH_DOWN, TOUCH_MOVE, TOUCH_UP};
        // a touch that begins on the keyboard is the keyboard's until it lifts
        if self.on_keys || (self.field.is_some() && kind == TOUCH_DOWN && py >= keyboard::TOP) {
            self.on_keys = kind != TOUCH_UP;
            let typed = self.typed();
            for key in self.keys.touch(kind, px, py, &typed) {
                self.input(key);
            }
            return;
        }
        let (x, y) = (px as f32 / fp::SCALE, py as f32 / fp::SCALE);
        let now = Instant::now();
        let stamp = scroll::stamp(self.stamp, now);
        match kind {
            TOUCH_DOWN => {
                let mut on = self.hits.iter().rev().find(|(_, r)| r.contains(px, py)).map(|(press, _)| *press);
                let bank = matches!(self.page, Page::Tile(_)) && self.field.is_none() && (BANK..FOOT - 8.0).contains(&y);
                // a bank that is still moving is caught; that touch chooses nothing
                if bank && self.flow.down(y, stamp, now) {
                    on = None;
                }
                if on.is_some() {
                    fp::feel::haptic("press");
                }
                self.down = Some(Down { x, y, on, moved: false, bank });
            }
            TOUCH_MOVE => {
                let Some(down) = &mut self.down else { return };
                // A finger that shakes or slides a little still means the tile it came down on. In
                // the bank a slide scrolls; elsewhere it is let go only once it has left the key.
                down.moved |= if down.bank {
                    (x - down.x).hypot(y - down.y) > fp::tokens::gesture::SLOP
                } else {
                    let on = down.on;
                    !self.hits.iter().any(|(press, r)| Some(*press) == on && r.inset(-16).contains(px, py))
                };
                if down.bank && down.moved {
                    self.flow.moved(y, stamp);
                }
            }
            TOUCH_UP => {
                let Some(down) = self.down.take() else { return };
                if down.bank {
                    self.flow.up(stamp, now);
                }
                match down.on {
                    Some(press) if !down.moved => self.act(press),
                    // a touch beside everything puts the keyboard away
                    None if !down.moved => self.field = None,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Move what is moving. True when the screen needs drawing.
    fn step(&mut self) -> bool {
        let now = violet::frame::time();
        let mut dirty = self.fading.moving();
        if self.field.is_some() != self.keys_up {
            self.keys_up = !self.keys_up;
            if self.keys_up { self.keys.show() } else { self.keys.hide() }
            dirty = true;
        }
        if self.keys.moving() {
            self.keys.advance(now);
            dirty = true;
        }
        if self.field.is_some() {
            let (keys, redraw) = self.keys.tick();
            dirty |= redraw || !keys.is_empty();
            for key in keys {
                self.input(key);
            }
        }
        if self.flow.moving() && self.down.is_none() {
            self.flow.step(now);
            dirty = true;
        }
        if self.spoken.is_some() && !self.voice.speaking() {
            self.spoken = None;
            dirty = true;
        }
        if self.voice.take_failure() {
            self.tell("The sound isn’t available");
            dirty = true;
        }
        if self.notice.as_ref().is_some_and(|(_, since)| since.elapsed() >= NOTICE) {
            self.notice = None;
            dirty = true;
        }
        while let Some(seen) = self.eye.as_ref().and_then(|eye| eye.seen.try_recv().ok()) {
            self.see(seen);
            dirty = true;
        }
        dirty
    }

    fn see(&mut self, seen: Seen) {
        match seen {
            Seen::Picture(view) => self.view = Some(view),
            Seen::Failed => {
                self.eye = None;
                self.blind = true;
            }
            Seen::Code(text) => match share::decode(&text) {
                Some((board, more)) => {
                    let name = board.name.clone();
                    self.add(board);
                    if self.notice.is_none() {
                        self.tell(if more { format!("Added {name}: its first {TILES} tiles") } else { format!("Added {name}") });
                    }
                }
                None => {
                    self.open(Page::New);
                    self.tell("That code couldn’t be read");
                }
            },
        }
    }

    /// How long nothing needs doing. None: until something is touched.
    fn wait(&self) -> Option<Duration> {
        if self.keys.moving() || self.flow.moving() || self.fading.moving() || self.field.is_some() != self.keys_up {
            return Some(Duration::ZERO);
        }
        let now = Instant::now();
        let notice = self.notice.as_ref().map(|(_, since)| (*since + NOTICE).saturating_duration_since(now));
        let keys = self.keys.next_tick().filter(|_| self.field.is_some()).map(|at| at.saturating_duration_since(now));
        let busy = (self.spoken.is_some() || self.voice.speaking() || self.eye.is_some()).then_some(Duration::from_millis(30));
        [notice, keys, busy].into_iter().flatten().min()
    }

    /// Another application came to the front.
    fn let_go(&mut self) {
        self.down = None;
        self.on_keys = false;
        self.keys.cancel();
        if matches!(self.page, Page::Camera(_)) {
            // (the camera runs only while this is in front)
            self.back();
        }
    }
}

fn stamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

fn main() {
    let mut screen = Screen::open().expect("display");
    let mut cv = screen.canvas();
    let input = violet::events().expect("input");
    let mut app = App::new(Book::load(BASE));
    app.draw(&mut cv);
    screen.show_all(&cv);
    println!("aac: ready");
    // a frame that is wanted before it is due waits for it (as in Notes)
    let mut pending: Option<Duration> = None;
    loop {
        let mut next = match pending.or_else(|| app.wait()) {
            Some(timeout) => match input.recv_timeout(timeout) {
                Ok(e) => Some(e),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            },
            None => match input.recv() {
                Ok(e) => Some(e),
                Err(_) => return,
            },
        };
        let mut dirty = app.step() || pending.is_some();
        pending = None;
        while let Some(e) = next {
            if e.kind == device::LIFECYCLE {
                app.let_go();
                if e.focus_gained() {
                    fp::refresh();
                }
                dirty = true;
            } else if matches!(e.kind, device::TOUCH_DOWN | device::TOUCH_MOVE | device::TOUCH_UP) {
                app.stamp = e.t_us;
                app.touch(e.kind, e.x, e.y);
                dirty = true;
            } else if let Some(key) = keyboard::from_event(&e) {
                app.input(key);
                dirty = true;
            }
            next = input.try_recv().ok();
        }
        if dirty {
            let due = violet::frame::due();
            if !due.is_zero() {
                pending = Some(due);
                continue;
            }
            app.draw(&mut cv);
            screen.show_all(&cv);
        }
    }
}
