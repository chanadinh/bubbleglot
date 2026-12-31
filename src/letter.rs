//! Draws the translated text in the shape of its bubble or box.
use crate::{
    flux,
    page::{self, Block, Color, Rect},
};
use anyhow::{Context, Result, bail};
use image::RgbaImage;
use rustybuzz::{UnicodeBuffer, ttf_parser};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};
use tiny_skia::{FillRule, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};
use unicode_normalization::UnicodeNormalization;

/// How one mood looks; see fonts.json.
#[derive(Clone, Deserialize)]
pub struct Style {
    pub font: String,
    pub squeeze: f64,
    pub weight: f64,
    pub size: f64,
}

pub type Styles = HashMap<String, Style>;

pub fn fonts_file() -> PathBuf {
    crate::data_dir().join("fonts.json")
}

/// The built-in styles, or the user's own fonts.json.
pub fn styles() -> Result<Styles> {
    let text = std::fs::read_to_string(fonts_file()).unwrap_or_else(|_| include_str!("../fonts.json").into());
    let styles: Styles = serde_json::from_str(&text).context("fonts.json has a typing mistake")?;
    if !styles.contains_key("speech") {
        bail!("fonts.json has no \"speech\" style");
    }
    Ok(styles)
}

/// Free comic fonts inside the app, with every letter of its languages. They stand in for the fonts
/// of fonts.json that a computer does not have.
macro_rules! free {
    ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../fonts/", $name, ".ttf")) as &[u8])),*] };
}
static FREE: [(&str, &[u8]); 7] = free![
    "Itim-Regular", "PatrickHand-Regular", "Mali-MediumItalic", "Bangers-Regular", "Mynerve-Regular",
    "SedgwickAve-Regular", "Mali-Bold"
];

/// The free font for a mood, and how bold it is.
fn free_font(mood: &str) -> (&'static str, f64) {
    match mood {
        "narration" => ("PatrickHand-Regular", 2.0),
        "thought" => ("Mali-MediumItalic", 0.0),
        "shout" | "angry" => ("Bangers-Regular", 0.0),
        "whisper" => ("Mynerve-Regular", 0.0),
        "nervous" | "scary" => ("SedgwickAve-Regular", 2.0),
        "happy" => ("Mali-Bold", 0.0),
        _ => ("Itim-Regular", 0.0),
    }
}

static FONTS: LazyLock<fontdb::Database> = LazyLock::new(|| {
    let mut fonts = fontdb::Database::new();
    fonts.load_system_fonts();
    if let Some(local) = dirs::data_local_dir() {
        fonts.load_fonts_dir(local.join("Microsoft/Windows/Fonts"));
    }
    // The PC version comes with a "fonts" folder next to it.
    if let Some(beside) = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("fonts"))) {
        fonts.load_fonts_dir(beside);
    }
    for (_, data) in FREE {
        fonts.load_font_data(data.to_vec());
    }
    fonts
});

/// One lettering style: a font, how much it is narrowed, and how bold it is.
#[derive(Clone)]
pub struct Face {
    pub name: String,
    data: Arc<Vec<u8>>,
    index: u32,
    squeeze: f64,
    weight: f64,
    small: bool,
    /// Height of a capital letter in font units.
    capital: f64,
}

/// Font data by name, so that a page does not read the same file for every bubble.
static LOADED: LazyLock<Mutex<HashMap<String, Option<(Arc<Vec<u8>>, u32)>>>> = LazyLock::new(Default::default);

/// "000 Entrails BB [TeddyBear]" is called "000-Entrails-BB-TeddyBear" on a Mac.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn load(name: &str) -> Option<(Arc<Vec<u8>>, u32)> {
    let mut loaded = LOADED.lock().unwrap();
    loaded
        .entry(name.into())
        .or_insert_with(|| {
            let id = FONTS.faces().find(|f| plain(&f.post_script_name) == plain(name))?.id;
            FONTS.with_face_data(id, |data, index| (Arc::new(data.to_vec()), index))
        })
        .clone()
}

impl Face {
    fn open(name: &str, squeeze: f64, weight: f64) -> Option<Face> {
        let (data, index) = load(name)?;
        let font = ttf_parser::Face::parse(&data, index).ok()?;
        let height = |c| Some(font.glyph_bounding_box(font.glyph_index(c)?)?.height() as f64);
        let (a, capital) = (height('a')?, height('H')?);
        // Comic fonts often draw capitals for small letters too, with a plain I.
        let small = a > height('A')? * 0.85;
        (capital > 0.0).then(|| Face { name: name.into(), data: data.clone(), index, squeeze, weight, small, capital })
    }

    /// The mood's font if this computer has it with every letter, or else the free one for that mood.
    /// Many comic fonts were made for one language and lack letters such as ñ or ö.
    pub fn choose(styles: &Styles, mood: &str, text: &str) -> Result<Face> {
        let own = styles.get(mood).unwrap_or(&styles["speech"]);
        let own = (own.font.as_str(), own.squeeze, own.weight);
        let (free, weight) = free_font(mood);
        // Any other font only has to have the letters.
        let fallback = ["ChalkboardSE-Regular", "ComicSansMS", "HelveticaNeue-Bold", "Arial-BoldMT", "SegoeUI-Bold"];
        ([own, (free, 1.0, weight)].into_iter().chain(fallback.map(|f| (f, 1.0, 0.0))))
            .filter_map(|(name, squeeze, weight)| Face::open(name, squeeze, weight))
            .find(|face| face.has(text))
            .context("found no font with all the letters of this text")
    }

    fn has(&self, text: &str) -> bool {
        let Ok(font) = ttf_parser::Face::parse(&self.data, self.index) else { return false };
        self.set(text).chars().all(|c| c.is_whitespace() || font.glyph_index(c).is_some_and(|g| g.0 != 0))
    }

    fn set(&self, text: &str) -> String {
        if self.small { text.to_lowercase() } else { text.to_uppercase() }.nfc().collect()
    }

    /// Pixels per font unit when capitals are this tall.
    fn scale(&self, capitals: f64) -> f64 {
        capitals / self.capital
    }

    fn shape(&self, text: &str) -> Option<rustybuzz::GlyphBuffer> {
        let font = rustybuzz::Face::from_slice(&self.data, self.index)?;
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        Some(rustybuzz::shape(&font, &[], buffer))
    }

    /// Width when capitals are one pixel tall.
    fn width(&self, text: &str) -> f64 {
        let glyphs = self.shape(text);
        let units: i32 = glyphs.iter().flat_map(|g| g.glyph_positions()).map(|p| p.x_advance).sum();
        units as f64 * self.squeeze / self.capital
    }

    /// Draws one line, or with `edge` only the outline that goes behind it.
    fn draw(&self, canvas: &mut PixmapMut, text: &str, x: f64, base: f64, capitals: f64, ink: Color, edge: bool) {
        let (Some(glyphs), Ok(font)) = (self.shape(text), ttf_parser::Face::parse(&self.data, self.index)) else {
            return;
        };
        let scale = self.scale(capitals);
        let mut pen = Pen { path: PathBuilder::new(), x, y: base, sx: scale * self.squeeze, sy: scale };
        for (info, at) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
            let (left, line) = (pen.x, pen.y);
            pen.x += at.x_offset as f64 * pen.sx;
            pen.y -= at.y_offset as f64 * pen.sy;
            font.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut pen);
            (pen.x, pen.y) = (left + at.x_advance as f64 * pen.sx, line);
        }
        let Some(path) = pen.path.finish() else { return };
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        paint.set_color_rgba8(ink[0] as u8, ink[1] as u8, ink[2] as u8, 255);
        canvas.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        let weight = self.weight / 100.0 * scale * font.units_per_em() as f64;
        let width = weight + if edge { (capitals * 0.25).max(2.0) } else { 0.0 };
        if width > 0.0 {
            let stroke = Stroke { width: width as f32, line_join: LineJoin::Round, ..Stroke::default() };
            canvas.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

struct Pen {
    path: PathBuilder,
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
}

impl Pen {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        ((self.x + x as f64 * self.sx) as f32, (self.y - y as f64 * self.sy) as f32)
    }
}

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        let ((a, b), (x, y)) = (self.at(a, b), self.at(x, y));
        self.path.quad_to(a, b, x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        let ((a, b), (c, d), (x, y)) = (self.at(a, b), self.at(c, d), self.at(x, y));
        self.path.cubic_to(a, b, c, d, x, y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// The empty space around one text, after the old text has been blanked.
pub struct Room<'a> {
    p: &'a RgbaImage,
    color: Color,
    text: Rect,
    others: Vec<Rect>,
    pub is_box: bool,
    /// On artwork: there is no bubble, so the text keeps to its old place.
    art: bool,
    /// A sound fills its bubble, like the one before it.
    sound: bool,
    center: (f64, f64),
    width: f64,
    height: f64,
    /// Halfway to the text above and below.
    ceiling: f64,
    floor: f64,
}

impl<'a> Room<'a> {
    pub fn new(p: &'a RgbaImage, color: Color, text: Rect, others: &[Rect]) -> Room<'a> {
        let center = (text.mid_x(), text.mid_y());
        let (mut ceiling, mut floor) = (0f64, f64::INFINITY);
        for o in others.iter().filter(|o| o.right() > text.x && o.x < text.right()) {
            if o.mid_y() > text.mid_y() {
                floor = floor.min((text.bottom() + o.y) / 2.0);
            }
            if o.mid_y() < text.mid_y() {
                ceiling = ceiling.max((text.y + o.bottom()) / 2.0);
            }
        }
        let mut room = Room {
            p, color, text, others: others.to_vec(), is_box: false, art: false, sound: false, center, width: 0.0, height: 0.0, ceiling, floor,
        };
        let (far_x, far_y) = (text.w * 1.5, text.h * 1.5);
        let up = room.reach(center, 0, -1, far_y).min(center.1 - ceiling);
        let down = room.reach(center, 0, 1, far_y).min(floor - center.1);
        let (left, right) = (room.reach(center, -1, 0, far_x), room.reach(center, 1, 0, far_x));
        (room.width, room.height) = (left + right, up + down);
        // A box is as wide near its top and bottom as in the middle; a bubble is not.
        if up < far_y && down < far_y && left < far_x && right < far_x {
            let (w, h) = (room.width, room.height);
            room.is_box = [center.1 - up + h * 0.08, center.1 + down - h * 0.08].iter().all(|&y| {
                let at = (center.0, y);
                (room.reach(at, -1, 0, w) - left).abs() < w * 0.04 && (room.reach(at, 1, 0, w) - right).abs() < w * 0.04
            });
        }
        if room.is_box {
            room.center = (center.0 + (right - left) / 2.0, center.1 + (down - up) / 2.0);
        }
        room
    }

    /// The place of a text on artwork, a little larger than before if there is space.
    pub fn on_art(p: &'a RgbaImage, text: Rect, others: &[Rect]) -> Room<'a> {
        let center = (text.mid_x(), text.mid_y());
        let (mut wide, mut high) = (text.w * 0.7, text.h * 0.7); // half of its size
        for o in others {
            let across = text.right().min(o.right()) - text.x.max(o.x);
            let down = text.bottom().min(o.bottom()) - text.y.max(o.y);
            // Other texts are beside this one, or above or below it. Growing stops halfway to them.
            let (gap_x, gap_y) = (-across / 2.0, -down / 2.0);
            if gap_x >= gap_y && down > -text.h * 0.4 {
                wide = wide.min(text.w / 2.0 + gap_x);
            } else if gap_y > gap_x && across > -text.w * 0.4 {
                high = high.min(text.h / 2.0 + gap_y);
            }
        }
        let wide = wide.max(text.w * 0.4).min(center.0).min(p.width() as f64 - center.0);
        let high = high.max(text.h * 0.4).min(center.1).min(p.height() as f64 - center.1);
        Room {
            p, color: [0; 3], text, others: vec![], is_box: false, art: true, sound: false, center,
            width: 2.0 * wide, height: 2.0 * high, ceiling: 0.0, floor: f64::INFINITY,
        }
    }

    /// Steps until the color changes.
    fn reach(&self, from: (f64, f64), dx: i32, dy: i32, most: f64) -> f64 {
        let (mut x, mut y, mut steps) = (from.0 as i32, from.1 as i32, 0.0);
        while steps < most
            && (0..self.p.width() as i32).contains(&x)
            && (0..self.p.height() as i32).contains(&y)
            && page::close(page::color(self.p, x, y), self.color, 60)
        {
            x += dx;
            y += dy;
            steps += 1.0;
        }
        steps
    }

    /// Free width for a line between these rows, centered in the bubble.
    fn free(&self, top: f64, bottom: f64) -> f64 {
        if top < self.ceiling || bottom > self.floor {
            return 0.0;
        }
        if self.art {
            return self.width;
        }
        let mut half = self.width.max(self.text.w);
        // The space between the lines can touch the border.
        let spare = if self.sound { (bottom - top) * 0.12 } else { 0.0 };
        let (mut y, bottom) = (top + spare, bottom - spare);
        while y <= bottom {
            let at = (self.center.0, y);
            half = half.min(self.reach(at, -1, 0, half)).min(self.reach(at, 1, 0, half));
            y += 2.0;
        }
        // Joined bubbles: stay on this side of the halfway line to the other text.
        for o in self.others.iter().filter(|o| bottom > o.y - o.h * 0.3 && top < o.bottom() + o.h * 0.3) {
            if o.x > self.text.right() {
                half = half.min((self.text.right() + o.x) / 2.0 - self.center.0);
            }
            if o.right() < self.text.x {
                half = half.min(self.center.0 - (self.text.x + o.right()) / 2.0);
            }
        }
        2.0 * half.max(0.0)
    }
}

/// The parts between which a line may end. French puts a space before "!", but never a new line.
fn split(text: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![];
    for word in text.split_whitespace() {
        match words.last_mut() {
            Some(last) if last == "«" || word.chars().all(|c| "!?:;»".contains(c)) => *last += &format!(" {word}"),
            _ => words.push(word.into()),
        }
    }
    words
}

/// The words of one text and their widths when capitals are one pixel tall.
struct Words {
    words: Vec<String>,
    sums: Vec<f64>,
    space: f64,
}

impl Words {
    fn new(words: Vec<String>, width: impl Fn(&str) -> f64) -> Words {
        let mut sums = vec![0.0];
        for w in &words {
            sums.push(sums.last().unwrap() + width(w));
        }
        Words { words, sums, space: width("a a") - width("aa") }
    }
    fn line(&self, from: usize, to: usize) -> f64 {
        self.sums[to] - self.sums[from] + self.space * (to - from).saturating_sub(1) as f64
    }
}

struct Placed {
    text: String,
    x: f64,
    mid_y: f64,
}

/// Breaks the words so the text takes the shape of its space: an oval in a
/// bubble (short, long, short), an even block in a box.
fn layout(text: &Words, capitals: f64, room: &Room) -> Option<Vec<Placed>> {
    let n = text.words.len();
    let (step, margin) = (capitals * 1.75, capitals * if room.art || room.sound { 0.1 } else if room.is_box { 0.7 } else { 0.9 });
    let line = |a, b| text.line(a, b) * capitals;
    let mut best: Option<(f64, Vec<usize>, f64)> = None;
    for count in 1..=n.min(14) {
        let tall = step * count as f64;
        if tall + 2.0 * margin > room.height && count > 1 {
            break;
        }
        let top = room.center.1 - tall / 2.0;
        let limits: Vec<f64> = (0..count)
            .map(|i| {
                let y = top + step * i as f64;
                room.free(y, y + step) - 2.0 * margin
            })
            .collect();
        let shape: Vec<f64> = (0..count)
            .map(|i| {
                if room.is_box || room.art || count < 3 {
                    return 1.0;
                }
                let y = (i as f64 + 0.5) / count as f64 * 2.0 - 1.0;
                (1.0 - 0.85 * y * y).sqrt()
            })
            .collect();
        let ideal = line(0, n) / shape.iter().sum::<f64>();
        // cost[i][w]: best cost of putting the first w words on the first i lines.
        let mut cost = vec![vec![f64::INFINITY; n + 1]; count + 1];
        let mut from = vec![vec![0usize; n + 1]; count + 1];
        cost[0][0] = 0.0;
        for i in 1..=count {
            for end in i..=n {
                for start in i - 1..end {
                    let width = line(start, end);
                    if cost[i - 1][start].is_infinite() || width > limits[i - 1] {
                        continue;
                    }
                    let mut off = width / ideal - shape[i - 1];
                    if room.is_box && i == count && off < 0.0 {
                        off *= 0.4; // a short last line is fine
                    }
                    // Avoid a stack of single words.
                    let single = if end - start == 1 && n > 3 && i > 1 && i < count { 0.12 } else { 0.0 };
                    let total = cost[i - 1][start] + off * off + single;
                    if total < cost[i][end] {
                        (cost[i][end], from[i][end]) = (total, start);
                    }
                }
            }
        }
        if cost[count][n].is_infinite() {
            continue;
        }
        // The whole text should be as wide or tall as the space it sits in.
        let proportion = ((ideal / tall) / (room.width / room.height)).ln();
        let total = cost[count][n] / count as f64 + 0.05 * proportion * proportion;
        if best.as_ref().is_none_or(|b| total < b.0) {
            let mut breaks = vec![n];
            for i in (1..=count).rev() {
                breaks.push(from[i][*breaks.last().unwrap()]);
            }
            breaks.reverse();
            best = Some((total, breaks, top));
        }
    }
    let (_, breaks, top) = best?;
    Some(
        breaks
            .windows(2)
            .enumerate()
            .map(|(i, b)| Placed {
                text: text.words[b[0]..b[1]].join(" "),
                x: room.center.0 - line(b[0], b[1]) / 2.0,
                mid_y: top + step * (i as f64 + 0.5),
            })
            .collect(),
    )
}

struct Job {
    text: Words,
    face: Face,
    mood: String,
    ink: Color,
    size: f64,
    /// The text had to shrink to fit.
    small: bool,
    place: usize,
    lines: Vec<Placed>,
}

impl Job {
    /// Moves the text, but never off the page.
    fn move_by(&mut self, right: f64, down: f64, page: (f64, f64)) {
        let half = self.size * 0.75;
        let left = self.lines.iter().map(|l| l.x).fold(f64::INFINITY, f64::min);
        let end = self.lines.iter().map(|l| l.x + self.face.width(&l.text) * self.size).fold(0.0, f64::max);
        let top = self.lines.iter().map(|l| l.mid_y - half).fold(f64::INFINITY, f64::min);
        let bottom = self.lines.iter().map(|l| l.mid_y + half).fold(0.0, f64::max);
        let (right, down) = (right.min(page.0 - end).max(-left), down.min(page.1 - bottom).max(-top));
        for line in &mut self.lines {
            line.x += right;
            line.mid_y += down;
        }
    }
}

/// What was drawn, and the texts that did not fit.
#[derive(Default)]
pub struct Report {
    pub lines: Vec<String>,
    pub no_room: Vec<String>,
}

/// Draws a page. With a `painter`, FLUX redraws the art behind removed text; its work is
/// kept, so that drawing the page again later is quick.
pub fn write(
    source: &Path, blocks: &[Block], out: &Path, styles: &Styles, painter: Option<&mut flux::Painter>,
) -> Result<Report> {
    let mut p = page::open(source)?;
    let h = p.height() as f64;
    // Text on artwork stays as it was unless there is something to put in its place.
    let shown: Vec<&Block> =
        blocks.iter().filter(|b| !b.keep && ((b.plain && !b.loose && !b.drawn) || b.new.as_deref().is_some_and(|n| !n.trim().is_empty()))).collect();
    let rects: Vec<Rect> = shown.iter().map(|b| b.rect(&p)).collect();
    let colors: Vec<Color> = shown.iter().map(|b| if b.plain { page::blank(&mut p, b) } else { [0; 3] }).collect();
    let rooms: Vec<Room> = (0..shown.len())
        .map(|i| {
            let others: Vec<Rect> = rects.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| *r).collect();
            if shown[i].plain {
                Room { sound: shown[i].loose, ..Room::new(&p, colors[i], rects[i], &others) }
            } else {
                Room::on_art(&p, rects[i], &others)
            }
        })
        .collect();
    let mut heights: Vec<f64> = shown.iter().filter(|b| b.plain).map(|b| b.line_height * h).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights.get(heights.len() / 2).copied().unwrap_or(0.0);

    let (mut report, mut jobs) = (Report::default(), Vec::<Job>::new());
    for (i, block) in shown.iter().enumerate() {
        let text = block.new.as_deref().unwrap_or("").trim();
        if text.is_empty() {
            continue;
        }
        let mood = block.mood.clone().unwrap_or(if rooms[i].is_box { "narration" } else { "speech" }.into());
        let style = styles.get(&mood).unwrap_or(&styles["speech"]);
        let face = Face::choose(styles, &mood, text)?;
        let words = split(&face.set(text));
        let words = Words::new(words, |s| face.width(s));
        // Lettering that was clearly larger than the rest stays larger.
        let own = block.line_height * h;
        let mut size = if rooms[i].art || own > usual * 1.35 { own } else { usual } * style.size;
        let wanted = size;
        let mut lines = layout(&words, size, &rooms[i]);
        while lines.is_none() && size > 5.0 {
            size -= 0.5;
            lines = layout(&words, size, &rooms[i]);
        }
        let Some(lines) = lines else {
            report.no_room.push(text.into());
            continue;
        };
        let ink = if colors[i].iter().sum::<i32>() < 380 { [255; 3] } else { [0; 3] };
        jobs.push(Job { text: words, face, mood, ink, size, small: size < wanted, place: i, lines });
    }
    // Lines of ordinary speech share one size, and so do the narration boxes.
    let same = |j: &Job, group: (&str, bool)| j.mood == group.0 && rooms[j.place].art == group.1;
    for group in [("speech", false), ("narration", false), ("speech", true), ("narration", true)] {
        let mut fits: Vec<f64> = jobs.iter().filter(|j| same(j, group)).map(|j| j.size).collect();
        fits.sort_by(f64::total_cmp);
        let Some(&shared) = fits.get(fits.len().saturating_sub(1) / 2) else { continue };
        for job in jobs.iter_mut().filter(|j| same(j, group) && j.size > shared) {
            if let Some(lines) = layout(&job.text, shared, &rooms[job.place]) {
                (job.lines, job.size) = (lines, shared);
            }
        }
    }
    let kinds: Vec<&str> = rooms.iter().map(|r| if r.art { "art" } else if r.is_box { "box" } else { "bubble" }).collect();
    let on_art: Vec<&Block> = jobs.iter().map(|j| shown[j.place]).filter(|b| !b.plain).collect();
    let bubbles: Vec<(Rect, Color)> = (0..shown.len()).filter(|&i| shown[i].plain).map(|i| (rects[i], colors[i])).collect();
    if !on_art.is_empty() {
        let done = page::erase(&mut p, &on_art, &bubbles);
        jobs.iter_mut().filter(|j| !shown[j.place].plain).zip(done.inks).for_each(|(job, ink)| job.ink = ink);
        let layer = match painter {
            Some(painter) => Some(flux::redraw(&p, &done.hole, &done.known, painter)?),
            None => flux::kept(out),
        };
        if let Some(layer) = &layer {
            flux::lay_over(&mut p, layer, &done.hole, &done.known);
            flux::keep(out, layer)?;
        }
    }
    let (wide, tall) = p.dimensions();
    let mut canvas = PixmapMut::from_bytes(&mut p, wide, tall).context("could not draw on the page")?;
    for job in &mut jobs {
        if let Some(moved) = shown[job.place].moved {
            job.move_by(moved[0] * wide as f64, moved[1] * tall as f64, (wide as f64, tall as f64));
        }
        // Capitals sit in the middle of the row.
        let mut draw = |line: &Placed, ink, edge| {
            job.face.draw(&mut canvas, &line.text, line.x, line.mid_y + job.size / 2.0, job.size, ink, edge);
        };
        // A thin outline keeps text readable on artwork and close to the border of a small bubble.
        let edge = match shown[job.place].plain {
            // Moved text may lie on anything.
            true => (job.small || shown[job.place].moved.is_some()).then_some(colors[job.place]),
            false => Some(if job.ink.iter().sum::<i32>() < 380 { [255; 3] } else { [0; 3] }),
        };
        if let Some(edge) = edge {
            job.lines.iter().for_each(|line| draw(line, edge, true));
        }
        job.lines.iter().for_each(|line| draw(line, job.ink, false));
        let lines: Vec<&str> = job.lines.iter().map(|l| l.text.as_str()).collect();
        report.lines.push(format!("{} {} {:.1} {}", kinds[job.place], job.mood, job.size, lines.join(" / ")));
    }
    let mut png = std::io::Cursor::new(vec![]);
    p.write_to(&mut png, image::ImageFormat::Png)?;
    crate::save(out, png.get_ref())?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// A white shape on gray, with the text area in its middle.
    fn picture(inside: impl Fn(f64, f64) -> bool) -> RgbaImage {
        RgbaImage::from_fn(400, 300, |x, y| {
            let white = inside((x as f64 - 200.0) / 150.0, (y as f64 - 150.0) / 120.0);
            Rgba(if white { [255, 255, 255, 255] } else { [90, 90, 90, 255] })
        })
    }
    const TEXT: Rect = Rect { x: 120.0, y: 100.0, w: 160.0, h: 100.0 };

    fn lines(room: &Room) -> Vec<usize> {
        let words = "a bb ccc dd eee ff ggg hh iii jj kkk ll mmm nn".split(' ').map(String::from).collect();
        let words = Words::new(words, |s| s.len() as f64);
        layout(&words, 12.0, room).unwrap().iter().map(|l| l.text.len()).collect()
    }

    #[test]
    fn the_free_fonts_have_every_letter() {
        let letters = "ẮẰẲẴẶẤẦẨẪẬẾỀỂỄỆỐỒỔỖỘỚỜỞỠỢỨỪỬỮỰỲÝỶỸỴĐ ÑÜÇÃÕŒÆÄÖßÎÏÈÙ ¿¡«»…!?&-0123456789";
        let styles = HashMap::from([("speech".to_string(), Style { font: "none".into(), squeeze: 1.0, weight: 0.0, size: 1.0 })]);
        for mood in crate::model::MOODS {
            let face = Face::choose(&styles, mood, letters).unwrap();
            assert_eq!(face.name, free_font(mood).0);
        }
        assert!(FREE.iter().all(|f| crate::model::MOODS.iter().any(|m| free_font(m).0 == f.0)));
    }

    #[test]
    fn french_marks_stay_with_their_word() {
        assert_eq!(split("« Quoi » ? Non !"), ["« Quoi » ?", "Non !"]);
        assert_eq!(split("! Wait... what?!"), ["!", "Wait...", "what?!"]);
    }

    #[test]
    fn text_is_an_oval_in_a_bubble() {
        let p = picture(|x, y| x * x + y * y < 1.0);
        let room = Room::new(&p, [255; 3], TEXT, &[]);
        assert!(!room.is_box);
        let widths = lines(&room);
        let longest = *widths.iter().max().unwrap();
        assert!(widths.len() >= 3 && widths[0] < longest && *widths.last().unwrap() < longest, "{widths:?}");
    }

    #[test]
    fn text_is_a_block_in_a_box() {
        let p = picture(|x, y| x.abs() < 1.0 && y.abs() < 1.0);
        let room = Room::new(&p, [255; 3], TEXT, &[]);
        assert!(room.is_box);
        let widths = lines(&room);
        let body = &widths[..widths.len() - 1];
        assert!(body.iter().max().unwrap() - body.iter().min().unwrap() <= 3, "{widths:?}");
    }

    #[test]
    fn text_on_artwork_keeps_its_place() {
        let p = picture(|_, _| false);
        let beside = Rect { x: 290.0, y: 100.0, w: 60.0, h: 100.0 };
        let room = Room::on_art(&p, TEXT, &[beside]);
        assert_eq!(room.width, 170.0); // up to halfway to the text beside it
        assert!(!lines(&room).is_empty());
    }

    #[test]
    fn font_names_match_on_every_system() {
        assert_eq!(plain("000 Entrails BB [TeddyBear]"), plain("000-Entrails-BB-TeddyBear"));
    }

    #[test]
    fn text_moves_but_stays_on_the_page() {
        let dir = std::env::temp_dir().join(format!("manga-test-{}-move", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        picture(|x, y| x * x + y * y < 1.0).save(dir.join("in.png")).unwrap();
        // Where the dark letters are: left, top, right, bottom.
        let ink = |moved| {
            let block = Block {
                text: "HI".into(), area: [0.4, 0.45, 0.2, 0.1], line_height: 0.08, plain: true, new: Some("CHÀO".into()), moved,
                ..Block::default()
            };
            write(&dir.join("in.png"), &[block], &dir.join("out.png"), &styles().unwrap(), None).unwrap();
            let p = image::open(dir.join("out.png")).unwrap().to_rgb8();
            let dark: Vec<(u32, u32)> = p.enumerate_pixels().filter(|(_, _, c)| c[0] < 40).map(|(x, y, _)| (x, y)).collect();
            let (xs, ys) = (|| dark.iter().map(|d| d.0), || dark.iter().map(|d| d.1));
            [xs().min().unwrap(), ys().min().unwrap(), xs().max().unwrap(), ys().max().unwrap()]
        };
        let (still, moved, far) = (ink(None), ink(Some([0.1, -0.2])), ink(Some([5.0, 5.0])));
        assert_eq!([moved[0], moved[2]], [still[0] + 40, still[2] + 40]);
        assert_eq!([moved[1], moved[3]], [still[1] - 60, still[3] - 60]);
        assert!(far[0] > 300 && far[2] < 400 && far[1] > 250 && far[3] < 300, "{far:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_kept_original_is_not_touched() {
        let dir = std::env::temp_dir().join(format!("manga-test-{}-keep", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        picture(|x, y| x * x + y * y < 1.0).save(dir.join("in.png")).unwrap();
        let same = |keep| {
            let block = Block {
                text: "HI".into(), area: [0.4, 0.45, 0.2, 0.1], line_height: 0.08, plain: true, new: Some("CHÀO".into()), keep,
                ..Block::default()
            };
            write(&dir.join("in.png"), &[block], &dir.join("out.png"), &styles().unwrap(), None).unwrap();
            let open = |name| image::open(dir.join(name)).unwrap().to_rgb8();
            open("in.png") == open("out.png")
        };
        assert_eq!([same(true), same(false)], [true, false]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joined_bubbles_keep_apart() {
        let p = picture(|_, _| true);
        let below = Rect { x: 150.0, y: 210.0, w: 160.0, h: 60.0 };
        let room = Room::new(&p, [255; 3], TEXT, &[below]);
        assert_eq!(room.free(190.0, 206.0), 0.0);
        assert!(room.free(150.0, 170.0) > 100.0);
    }
}
