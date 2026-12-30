//! Finds the blocks of text on a page.
use crate::ocr;
use anyhow::{Context, Result};
use image::RgbaImage;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn mid_x(&self) -> f64 {
        self.x + self.w / 2.0
    }
    pub fn mid_y(&self) -> f64 {
        self.y + self.h / 2.0
    }
    pub fn union(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        Rect { x, y, w: self.right().max(o.right()) - x, h: self.bottom().max(o.bottom()) - y }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Draft {
    pub new: String,
    pub mood: String,
}

/// One bubble or box. Saved next to each page as JSON.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub text: String,
    /// x, y, width, height of the text, 0 to 1 from the top left.
    #[serde(rename = "box")]
    pub area: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<[f64; 4]>>,
    pub line_height: f64,
    /// false: the text sits on artwork, so it is left alone.
    pub plain: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
    /// What the model wrote, to tell which lines were corrected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
}

impl Block {
    pub fn rect(&self, p: &RgbaImage) -> Rect {
        let (w, h) = (p.width() as f64, p.height() as f64);
        Rect { x: self.area[0] * w, y: self.area[1] * h, w: self.area[2] * w, h: self.area[3] * h }
    }
}

pub type Color = [i32; 3];

pub fn color(p: &RgbaImage, x: i32, y: i32) -> Color {
    let c = p.get_pixel(x as u32, y as u32).0;
    [c[0] as i32, c[1] as i32, c[2] as i32]
}

pub fn close(a: Color, b: Color, most: i32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < most)
}

/// Pixel rectangle with inclusive edges.
#[derive(Clone, Copy)]
struct Pixels {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

impl Pixels {
    fn new(p: &RgbaImage, x0: f64, y0: f64, x1: f64, y1: f64) -> Pixels {
        let (w, h) = (p.width() as i32 - 1, p.height() as i32 - 1);
        let (x0, y0) = ((x0 as i32).clamp(0, w), (y0 as i32).clamp(0, h));
        Pixels { x0, y0, x1: (x1 as i32).clamp(x0, w), y1: (y1 as i32).clamp(y0, h) }
    }
    fn holds(&self, (x, y): (i32, i32)) -> bool {
        (self.x0..=self.x1).contains(&x) && (self.y0..=self.y1).contains(&y)
    }
    fn edges(&self) -> impl Iterator<Item = (i32, i32)> + use<> {
        let Pixels { x0, y0, x1, y1 } = *self;
        (x0..=x1).flat_map(move |x| [(x, y0), (x, y1)]).chain((y0..=y1).flat_map(move |y| [(x0, y), (x1, y)]))
    }
}

/// Points around the lines of one text, following its shape: a rectangle
/// around the whole text would stick out of a round bubble at the corners.
fn outline(rows: &[Pixels]) -> Vec<(i32, i32)> {
    let mut points = vec![];
    for (i, row) in rows.iter().enumerate() {
        points.extend(row.edges().filter(|&at| !rows.iter().enumerate().any(|(j, o)| j != i && o.holds(at))));
    }
    points
}

/// The usual color of these points.
fn middle(p: &RgbaImage, points: &[(i32, i32)]) -> Color {
    let mut out = [255; 3];
    if !points.is_empty() {
        for (c, out) in out.iter_mut().enumerate() {
            let mut all: Vec<i32> = points.iter().map(|&(x, y)| color(p, x, y)[c]).collect();
            all.sort_unstable();
            *out = all[all.len() / 2];
        }
    }
    out
}

/// Paints over the old text and returns the color around it.
pub fn blank(p: &mut RgbaImage, block: &Block) -> Color {
    let (w, h) = (p.width() as f64, p.height() as f64);
    let own = [block.area];
    let mut rows: Vec<Pixels> = (block.lines.as_deref().unwrap_or(&own).iter())
        .map(|r| {
            let (x1, y1) = (((r[0] + r[2]) * w).round() - 1.0, ((r[1] + r[3]) * h).round() - 1.0);
            Pixels::new(p, (r[0] * w).round(), (r[1] * h).round(), x1, y1)
        })
        .collect();
    let paint = middle(p, &outline(&rows));
    // Also paint the gaps between the lines.
    for i in 1..rows.len() {
        let (a, b) = (rows[i - 1], rows[i]);
        if b.y0 > a.y1 && a.x1.min(b.x1) > a.x0.max(b.x0) {
            rows.push(Pixels { x0: a.x0.max(b.x0), y0: a.y1, x1: a.x1.min(b.x1), y1: b.y0 });
        }
    }
    let fill = image::Rgba([paint[0] as u8, paint[1] as u8, paint[2] as u8, 255]);
    for b in rows {
        for y in b.y0..=b.y1 {
            for x in b.x0..=b.x1 {
                p.put_pixel(x as u32, y as u32, fill);
            }
        }
    }
    paint
}

/// Opens a page on a white background.
pub fn open(path: &Path) -> Result<RgbaImage> {
    let reader = image::ImageReader::open(path)?.with_guessed_format()?;
    let mut p = reader.decode().with_context(|| format!("could not read {}", path.display()))?.into_rgba8();
    for c in p.pixels_mut() {
        let a = c.0[3] as u32;
        for v in &mut c.0[..3] {
            *v = ((*v as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
        c.0[3] = 255;
    }
    Ok(p)
}

/// Joins lines of text that belong to the same bubble.
fn group(mut lines: Vec<ocr::Line>) -> Vec<Vec<ocr::Line>> {
    // Page credits and web addresses are not dialogue.
    static ADDRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w\.[a-z]{2,}|www|http|@").unwrap());
    lines.retain(|l| !ADDRESS.is_match(&l.text) && !l.text.trim().is_empty());
    lines.sort_by(|a, b| a.area.y.total_cmp(&b.area.y));
    let mut groups: Vec<Vec<ocr::Line>> = vec![];
    for line in lines {
        let found = groups.iter().position(|group| {
            let (last, r) = (group.last().unwrap(), line.area);
            // "wait..." followed by "...what?" is two joined bubbles.
            if last.text.ends_with("..") && line.text.starts_with("..") {
                return false;
            }
            let last = last.area;
            let overlap = last.right().min(r.right()) - last.x.max(r.x);
            overlap > 0.3 * last.w.min(r.w)
                && r.y - last.bottom() < 1.1 * last.h.min(r.h)
                && last.h.max(r.h) < 2.5 * last.h.min(r.h)
        });
        match found {
            Some(i) => groups[i].push(line),
            None => groups.push(vec![line]),
        }
    }
    groups
}

pub fn read(path: &Path, language: &str) -> Result<Vec<Block>> {
    let mut p = open(path)?;
    let groups = group(ocr::lines(&p, language)?);
    let (w, h) = (p.width() as f64, p.height() as f64);
    let part = |b: &Pixels| {
        let (x, y) = (b.x0 as f64 / w, b.y0 as f64 / h);
        [x, y, (b.x1 - b.x0 + 1) as f64 / w, (b.y1 - b.y0 + 1) as f64 / h]
    };
    let mut blocks: Vec<Block> = groups
        .iter()
        .map(|group| {
            let mut heights: Vec<f64> = group.iter().map(|l| l.area.h).collect();
            heights.sort_by(f64::total_cmp);
            let line = heights[heights.len() / 2];
            let pad = (line * 0.2).max(2.0);
            let grow = |r: Rect| Pixels::new(&p, r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad);
            let rows: Vec<Pixels> = group.iter().map(|l| grow(l.area)).collect();
            let around = outline(&rows);
            let usual = middle(&p, &around);
            let same = around.iter().filter(|&&(x, y)| close(color(&p, x, y), usual, 40)).count();
            Block {
                text: group.iter().map(|l| l.text.trim()).collect::<Vec<_>>().join(" "),
                area: part(&grow(group.iter().skip(1).fold(group[0].area, |r, l| r.union(&l.area)))),
                lines: Some(rows.iter().map(part).collect()),
                line_height: line / h,
                plain: same as f64 > around.len() as f64 * 0.9,
                ..Block::default()
            }
        })
        .collect();
    let colors: Vec<Option<Color>> = blocks.iter().map(|b| b.plain.then(|| blank(&mut p, b))).collect();
    for (block, paint) in blocks.iter_mut().zip(colors) {
        if let Some(paint) = paint {
            let is_box = crate::letter::Room::new(&p, paint, block.rect(&p), &[]).is_box;
            block.shape = Some(if is_box { "box" } else { "bubble" }.into());
        }
    }
    Ok(blocks)
}

/// Rows from the top; manga reads each row from right to left.
pub fn reading_order(mut blocks: Vec<Block>, left_to_right: bool) -> Vec<Block> {
    blocks.sort_by(|a, b| a.area[1].total_cmp(&b.area[1]));
    let mut rows: Vec<Vec<Block>> = vec![];
    for block in blocks {
        match rows.last_mut() {
            Some(row) if block.area[1] + block.area[3] / 2.0 < row[0].area[1] + row[0].area[3] => row.push(block),
            _ => rows.push(vec![block]),
        }
    }
    for row in &mut rows {
        row.sort_by(|a, b| a.area[0].total_cmp(&b.area[0]));
        if !left_to_right {
            row.reverse();
        }
    }
    rows.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str, x: f64, y: f64) -> ocr::Line {
        ocr::Line { text: text.into(), area: Rect { x, y, w: 100.0, h: 20.0 } }
    }

    #[test]
    fn groups_lines_into_bubbles() {
        let lines = vec![
            line("the window?", 10.0, 44.0),
            line("...why can I", 0.0, 0.0),
            line("see it through", 5.0, 22.0),
            line("Other bubble", 300.0, 10.0),
            line("read at site.moe", 0.0, 500.0),
            line("wait...", 600.0, 0.0),
            line("...what?", 600.0, 22.0),
        ];
        let texts: Vec<String> =
            group(lines).iter().map(|g| g.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ")).collect();
        assert_eq!(texts, ["...why can I see it through the window?", "wait...", "Other bubble", "...what?"]);
    }

    #[test]
    fn order_follows_the_reading_direction() {
        let block = |t: &str, x, y| Block { text: t.into(), area: [x, y, 0.2, 0.1], ..Block::default() };
        let page = vec![block("c", 0.1, 0.6), block("b", 0.1, 0.02), block("a", 0.7, 0.04)];
        let names = |ltr| reading_order(page.clone(), ltr).iter().map(|b| b.text.clone()).collect::<String>();
        assert_eq!((names(false).as_str(), names(true).as_str()), ("abc", "bac"));
    }
}
