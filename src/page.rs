//! Finds the blocks of text on a page.
use crate::{burst, ocr};
use anyhow::{Context, Result};
use image::{RgbaImage, imageops};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::LazyLock};

pub(crate) static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}{2}").unwrap());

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
    /// false: the text sits on artwork, outside a bubble or box.
    pub plain: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// A few words without a bubble or box of their own: most often a sound.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub loose: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<String>,
    /// Who says it to whom, as far as the model could tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
    /// How far the reader moved the translation, right and down, as a part of the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved: Option<[f64; 2]>,
    /// The reader wants the original here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// The reader drew around this text because it was missed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub drawn: bool,
    /// `lines` follow the letters themselves, which can touch the border of their bubble.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// FLUX has not redrawn the art behind it yet, but that of the other texts on the page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unpainted: bool,
    /// What the model wrote, to tell which lines were corrected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
}

impl Block {
    /// Text on artwork is only worth translating when it has real words in it and can
    /// be erased cleanly, which a "sign" that is part of the drawing can not.
    pub fn wanted(&self, outside: bool) -> bool {
        !self.keep && (self.drawn || self.plain || outside && self.shape.as_deref() == Some("art") && WORD.is_match(&self.text))
    }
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
    if block.loose && !block.exact && let Some(bursts) = bursts(p, &rows) {
        bursts.iter().for_each(|b| b.clear(p));
        return [255; 3];
    }
    let around = outline(&rows);
    let paint = middle(p, &around);
    // Also paint the gaps between the lines.
    for i in 1..rows.len() {
        let (a, b) = (rows[i - 1], rows[i]);
        if !block.exact && b.y0 > a.y1 && a.x1.min(b.x1) > a.x0.max(b.x0) {
            rows.push(Pixels { x0: a.x0.max(b.x0), y0: a.y1, x1: a.x1.min(b.x1), y1: b.y0 });
        }
    }
    let fill = image::Rgba([paint[0] as u8, paint[1] as u8, paint[2] as u8, 255]);
    let border = if block.exact { vec![] } else { border(p, &rows, paint) };
    let kept: Vec<_> = border.iter().map(|&(x, y)| (x, y, *p.get_pixel(x as u32, y as u32))).collect();
    for b in rows {
        for y in b.y0..=b.y1 {
            for x in b.x0..=b.x1 {
                p.put_pixel(x as u32, y as u32, fill);
            }
        }
    }
    for (x, y, old) in kept {
        p.put_pixel(x as u32, y as u32, old);
    }
    paint
}

/// The small bubbles behind these lines, if letters cross the border of each.
fn bursts(p: &RgbaImage, rows: &[Pixels]) -> Option<Vec<burst::Burst>> {
    rows.iter().map(|r| burst::find(p, [r.x0, r.y0, r.x1, r.y1])).collect()
}

/// What runs into the area of a text from outside: the border of a small bubble, and the art behind it.
fn border(p: &RgbaImage, rows: &[Pixels], paint: Color) -> Vec<(i32, i32)> {
    let (w, h) = (p.width() as i32, p.height() as i32);
    let within = |at: (i32, i32)| rows.iter().any(|r| r.holds(at));
    let other = |(x, y): (i32, i32)| !close(color(p, x, y), paint, 40);
    let near = |(x, y): (i32, i32)| {
        around(x as usize, y as usize, w as usize, h as usize).map(move |(i, _)| (i as i32 % w, i as i32 / w))
    };
    // A letter can stick out a little, but a border runs on.
    let far = rows.iter().map(|r| r.y1 - r.y0 + 1).min().unwrap_or(0) as i32 / 2;
    let beyond = |(x, y): (i32, i32)| {
        rows.iter().all(|r| x < r.x0 as i32 - far || x > r.x1 as i32 + far || y < r.y0 as i32 - far || y > r.y1 as i32 + far)
    };
    let runs_on = |start: (i32, i32)| {
        let (mut path, mut been) = (vec![start], std::collections::HashSet::from([start]));
        while let Some(at) = path.pop() {
            if beyond(at) {
                return true;
            }
            path.extend(near(at).filter(|&n| !within(n) && other(n) && been.insert(n)));
        }
        false
    };
    let edge = |&at: &(i32, i32)| within(at) && other(at) && near(at).any(|n| !within(n) && other(n) && runs_on(n));
    let mut found: Vec<(i32, i32)> = rows.iter().flat_map(|r| r.edges()).filter(edge).collect();
    let mut seen: std::collections::HashSet<_> = found.iter().copied().collect();
    let mut next = 0;
    while next < found.len() {
        for at in near(found[next]).filter(|&at| within(at) && other(at)) {
            if seen.insert(at) {
                found.push(at);
            }
        }
        next += 1;
    }
    // With its soft edge.
    let soft: Vec<_> = found.iter().flat_map(|&at| near(at)).filter(|&at| within(at) && seen.insert(at)).collect();
    found.extend(soft);
    found
}

/// Joined pixels of one kind inside an area, skipping those that run into its edge:
/// letters end inside their own area, artwork does not.
pub(crate) fn islands(kind: &[bool], w: usize, h: usize) -> Vec<Vec<usize>> {
    let (mut seen, mut found) = (vec![false; kind.len()], vec![]);
    for start in 0..kind.len() {
        if !kind[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let (mut island, mut next, mut edge) = (vec![start], 0, false);
        while next < island.len() {
            let (x, y) = (island[next] % w, island[next] / w);
            next += 1;
            edge |= x == 0 || y == 0 || x == w - 1 || y == h - 1;
            for (i, _) in around(x, y, w, h) {
                if kind[i] && !seen[i] {
                    seen[i] = true;
                    island.push(i);
                }
            }
        }
        if !edge {
            found.push(island);
        }
    }
    found
}

pub(crate) fn around(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = (usize, bool)> {
    let steps = [(0, 1), (1, 0), (0, -1), (-1, 0), (1, 1), (1, -1), (-1, 1), (-1, -1)];
    steps.into_iter().enumerate().filter_map(move |(n, (dx, dy))| {
        let (x, y) = (x.checked_add_signed(dx)?, y.checked_add_signed(dy)?);
        (x < w && y < h).then_some((y * w + x, n < 4))
    })
}

/// Islands about as tall as a letter: not the dots and holes, and not the outline of a whole word.
fn like_letters(islands: Vec<Vec<usize>>, w: usize, line: f64) -> Vec<Vec<usize>> {
    let span = |all: &mut dyn Iterator<Item = usize>| {
        let (low, high) = all.fold((usize::MAX, 0), |(a, b), v| (a.min(v), b.max(v)));
        (high - low + 1) as f64
    };
    let fits = |i: &Vec<usize>| {
        let (wide, tall) = (span(&mut i.iter().map(|i| i % w)), span(&mut i.iter().map(|i| i / w)));
        tall > line * 0.2 && tall < line * 1.2 && wide < line * 1.6
    };
    islands.into_iter().filter(fits).collect()
}

/// How much of these islands lies within an island of the other kind.
pub(crate) fn nested(inner: &[Vec<usize>], outer: &[Vec<usize>], w: usize) -> usize {
    let frame = |island: &Vec<usize>| {
        let (xs, ys) = (island.iter().map(|i| i % w), island.iter().map(|i| i / w));
        (xs.clone().min(), ys.clone().min(), xs.max(), ys.max())
    };
    let outer: Vec<_> = outer.iter().map(frame).collect();
    let inside = |i: &&Vec<usize>| {
        let f = frame(i);
        outer.iter().any(|o| o.0 < f.0 && o.1 < f.1 && o.2 > f.2 && o.3 > f.3)
    };
    inner.iter().filter(inside).map(Vec::len).sum()
}

/// The letters of one text on artwork.
struct Letters {
    pixels: Vec<(i32, i32)>,
    ink: Color,
    /// How tall one letter is.
    tall: f64,
    /// Most lines have letters that stand out from the art.
    clear: bool,
}

fn letters(p: &RgbaImage, block: &Block) -> Letters {
    let (wide, high) = (p.width() as f64, p.height() as f64);
    let own = [block.area];
    let line = block.line_height * high;
    let more = line * 0.1;
    let rows = block.lines.as_deref().unwrap_or(&own).iter().map(|r| {
        let (x, y) = (r[0] * wide - more, r[1] * high - more);
        Pixels::new(p, x, y, (r[0] + r[2]) * wide + more, (r[1] + r[3]) * high + more)
    });
    let rows: Vec<Pixels> = rows.collect();
    let (x0, y0) = (rows.iter().map(|r| r.x0).min().unwrap(), rows.iter().map(|r| r.y0).min().unwrap());
    let (x1, y1) = (rows.iter().map(|r| r.x1).max().unwrap(), rows.iter().map(|r| r.y1).max().unwrap());
    let (w, h) = ((x1 - x0 + 1) as usize, (y1 - y0 + 1) as usize);
    let at = |i: usize| (x0 + (i % w) as i32, y0 + (i / w) as i32);
    let find = |dark: bool| {
        let fits = |c: Color| if dark { light(c) < 110 } else { light(c) > 150 };
        let kind: Vec<bool> =
            (0..w * h).map(|i| rows.iter().any(|r| r.holds(at(i))) && fits(color(p, at(i).0, at(i).1))).collect();
        islands(&kind, w, h)
    };
    // Black letters or white ones: whichever kind has more in it that looks like letters.
    let (black, white) = (find(true), find(false));
    let size = |all: &Vec<Vec<usize>>| all.iter().map(Vec::len).sum::<usize>();
    let shapes = (like_letters(black.clone(), w, line), like_letters(white.clone(), w, line));
    let inside = |inner: &Vec<Vec<usize>>, outer: &Vec<Vec<usize>>| nested(inner, outer, w) * 2 > size(outer);
    let dark = if inside(&shapes.0, &shapes.1) {
        true // black letters, each in its own white outline
    } else {
        size(&shapes.0) >= size(&shapes.1) && !inside(&shapes.1, &shapes.0)
    };
    let (all, shapes) = if dark { (black, shapes.0) } else { (white, shapes.1) };
    let mut heights: Vec<usize> = shapes
        .iter()
        .map(|i| i.iter().map(|i| i / w).max().unwrap() - i.iter().map(|i| i / w).min().unwrap() + 1)
        .collect();
    heights.sort_unstable();
    let tall = heights.get(heights.len() / 2).map_or(line * 0.6, |h| *h as f64);
    let mut pixels: Vec<(i32, i32)> = all.concat().into_iter().map(at).collect();
    let real: Vec<(i32, i32)> = shapes.concat().into_iter().map(at).collect();
    let ink = if real.is_empty() { if dark { [0; 3] } else { [255; 3] } } else { middle(p, &real) };
    // A line without clear letters goes as a whole.
    let mut unclear = 0;
    for r in &rows {
        let area = (r.x1 - r.x0 + 1) * (r.y1 - r.y0 + 1);
        if (pixels.iter().filter(|&&at| r.holds(at)).count() as i32) * 25 < area {
            unclear += 1;
            pixels.extend((r.y0..=r.y1).flat_map(|y| (r.x0..=r.x1).map(move |x| (x, y))));
        }
    }
    Letters { pixels, ink, tall, clear: unclear * 2 < rows.len() && heights.len() > 1 }
}

pub(crate) fn light(c: Color) -> i32 {
    (c[0] * 30 + c[1] * 59 + c[2] * 11) / 100
}

/// What `erase` did.
pub struct Erased {
    /// The color of each text's letters.
    pub inks: Vec<Color>,
    /// Pixels of art that were behind letters, and pixels of art that were not touched.
    pub hole: Vec<bool>,
    pub known: Vec<bool>,
}

/// Wipes texts that sit on artwork, all at once so that none of them smears into
/// another, and fills their place in from the art around it. `bubbles` are left alone.
pub fn erase(p: &mut RgbaImage, texts: &[&Block], bubbles: &[(Rect, Color)]) -> Erased {
    let (w, h) = (p.width() as usize, p.height() as usize);
    let index = |x: i32, y: i32| y as usize * w + x as usize;
    let mut colors: Vec<Color> =
        p.pixels().map(|c| [c.0[0] as i32, c.0[1] as i32, c.0[2] as i32]).collect();
    let mut gone = vec![false; w * h];
    let (mut inks, mut edges) = (vec![], vec![]);
    for block in texts {
        let Letters { pixels, ink, tall, .. } = letters(p, block);
        let mut ring: Vec<usize> = pixels.into_iter().map(|(x, y)| index(x, y)).collect();
        ring.iter().for_each(|&i| gone[i] = true);
        for _ in 0..2 {
            let edge: Vec<usize> = ring.iter().flat_map(|&i| around(i % w, i / w, w, h).map(|n| n.0)).collect();
            for i in edge {
                if !gone[i] {
                    gone[i] = true; // the soft edge of the letters
                    ring.push(i);
                }
            }
        }
        edges.push((ring, light(ink) < 128, (tall * 0.35) as usize));
        inks.push(ink);
    }
    // The inside of the bubbles and their border.
    let (mut bubble, mut owner) = (vec![false; w * h], vec![usize::MAX; w * h]);
    for (number, (r, paint)) in bubbles.iter().enumerate() {
        let start = index(r.mid_x() as i32, r.mid_y() as i32);
        let mut ring = vec![start];
        bubble[start] = true;
        while let Some(i) = ring.pop() {
            for (n, _) in around(i % w, i / w, w, h) {
                if !bubble[n] && !gone[n] && close(colors[n], *paint, 30) {
                    (bubble[n], owner[n]) = (true, number);
                    ring.push(n);
                }
            }
        }
    }
    for _ in 0..3 {
        let border: Vec<usize> = (0..w * h)
            .filter(|&i| !bubble[i] && around(i % w, i / w, w, h).any(|n| bubble[n.0]))
            .collect();
        border.into_iter().filter(|&i| !gone[i]).for_each(|i| bubble[i] = true);
    }
    // Follow the outline of the letters where it sticks out, and then the soft edge.
    for (mut ring, dark, most) in edges {
        for step in 0..most + 2 {
            let mut next = vec![];
            for &i in &ring {
                for (n, _) in around(i % w, i / w, w, h) {
                    let outline = if dark { light(colors[n]) > 190 } else { light(colors[n]) < 70 };
                    if !gone[n] && !bubble[n] && (outline || step >= most) {
                        gone[n] = true;
                        next.push(n);
                    }
                }
            }
            if step < most {
                ring.extend(next); // the soft edge starts from everything found so far
            } else {
                ring = next;
            }
        }
    }
    // Letters inside a bubble get its color, not that of the art around it.
    let mut inside = vec![usize::MAX; w * h];
    let edge = |i: &usize| !gone[*i] && around(i % w, i / w, w, h).any(|n| gone[n.0]);
    let mut queue: std::collections::VecDeque<usize> = (0..w * h).filter(edge).collect();
    queue.iter().for_each(|&i| inside[i] = owner[i]);
    let mut seen: Vec<bool> = gone.iter().map(|g| !g).collect();
    while let Some(i) = queue.pop_front() {
        for (n, _) in around(i % w, i / w, w, h) {
            if !seen[n] {
                (seen[n], inside[n]) = (true, inside[i]);
                queue.push_back(n);
            }
        }
    }
    let mut art = gone.clone();
    for i in (0..w * h).filter(|&i| gone[i] && inside[i] != usize::MAX) {
        (colors[i], bubble[i], art[i]) = (bubbles[inside[i]].1, true, false);
    }
    fill(&mut colors, &art, &bubble, w, h);
    for (i, c) in p.pixels_mut().enumerate().filter(|(i, _)| gone[*i]) {
        c.0 = [colors[i][0] as u8, colors[i][1] as u8, colors[i][2] as u8, 255];
    }
    let known = (0..w * h).map(|i| !gone[i] && !bubble[i]).collect();
    Erased { inks, hole: art, known }
}

/// Fills the missing pixels smoothly, from the edge inwards. Bubbles do not count as art.
fn fill(colors: &mut [Color], gone: &[bool], bubble: &[bool], w: usize, h: usize) {
    let mut values: Vec<[f32; 3]> = colors.iter().map(|c| c.map(|v| v as f32)).collect();
    let mut known: Vec<bool> = (0..w * h).map(|i| !gone[i] && !bubble[i]).collect();
    let mut order: Vec<usize> = vec![];
    let mut ring: Vec<usize> = (0..w * h).filter(|&i| gone[i]).collect();
    while !ring.is_empty() {
        let mut done = vec![];
        for &i in &ring {
            let near: Vec<usize> = around(i % w, i / w, w, h).map(|n| n.0).filter(|&n| known[n]).collect();
            if !near.is_empty() {
                let mean = |c| near.iter().map(|&n| values[n][c]).sum::<f32>() / near.len() as f32;
                done.push((i, [mean(0), mean(1), mean(2)]));
            }
        }
        if done.is_empty() {
            break; // nothing around to fill from
        }
        for (i, value) in done {
            (values[i], known[i]) = (value, true);
            order.push(i);
        }
        ring.retain(|&i| !known[i]);
    }
    order.sort_unstable();
    for _ in 0..150 {
        for &i in &order {
            let (mut sum, mut count) = ([0f32; 3], 0f32);
            for (n, _) in around(i % w, i / w, w, h).filter(|n| n.1 && known[n.0]) {
                (0..3).for_each(|c| sum[c] += values[n][c]);
                count += 1.0;
            }
            (0..3).for_each(|c| values[i][c] += 1.7 * (sum[c] / count - values[i][c]));
        }
    }
    // The smooth fill is only the start: rebuild the lines and shading from the art around it.
    crate::repair::repair(&mut values, gone, bubble, w, h);
    order.iter().for_each(|&i| colors[i] = values[i].map(|v| (v.round() as i32).clamp(0, 255)));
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

/// The lines of one text as pixels, with a little space around each.
fn padded(p: &RgbaImage, lines: &[ocr::Line]) -> Vec<Pixels> {
    let pad = (line_height(lines) * 0.2).max(2.0);
    let grow = |r: Rect| Pixels::new(p, r.x - pad, r.y - pad, r.right() + pad, r.bottom() + pad);
    lines.iter().map(|l| grow(l.area)).collect()
}

fn line_height(lines: &[ocr::Line]) -> f64 {
    let mut heights: Vec<f64> = lines.iter().map(|l| l.area.h).collect();
    heights.sort_by(f64::total_cmp);
    heights[heights.len() / 2]
}

/// Whether one even color surrounds these lines, as in a bubble or box.
fn is_plain(p: &RgbaImage, lines: &[ocr::Line]) -> bool {
    let around = outline(&padded(p, lines));
    let usual = middle(p, &around);
    let same = around.iter().filter(|&&(x, y)| close(color(p, x, y), usual, 40)).count();
    same * 10 > around.len() * 9
}

/// A white bubble also has some white to the left and right of its text, which
/// the white outline of letters on artwork does not.
fn in_bubble(p: &RgbaImage, lines: &[ocr::Line]) -> bool {
    let more = lines[0].area.h * 0.45;
    let sides = lines.iter().flat_map(|l| {
        let a = l.area;
        let r = Pixels::new(p, a.x - more, a.y, a.right() + more, a.bottom());
        (r.y0..=r.y1).flat_map(move |y| [(r.x0, y), (r.x1, y)])
    });
    let sides: Vec<(i32, i32)> = sides.collect();
    let white = sides.iter().filter(|&&(x, y)| close(color(p, x, y), [255; 3], 30)).count();
    // Letters of another text may touch it on one side.
    let around = outline(&padded(p, lines));
    let even = around.iter().filter(|&&(x, y)| close(color(p, x, y), [255; 3], 30)).count();
    even * 10 > around.len() * 7 && white * 10 > sides.len() * 8
}

/// The same word, with at most one letter read differently.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.trim().chars().collect(), b.trim().chars().collect());
    a.len() == b.len() && a.len() > 3 && a.iter().zip(&b).filter(|(a, b)| a != b).count() < 2
}

/// The even area around a text.
struct Around {
    /// It surrounds nearly every line of the text, and nothing sticks out of it.
    holds: bool,
    /// It also has the closed, full shape of a bubble or box.
    bubble: bool,
    /// It goes on far beyond the text, as in a bubble that is open to the white of the page.
    open: bool,
    /// How much larger it is than the text.
    size: f64,
}

fn around_text(p: &RgbaImage, lines: &[ocr::Line]) -> Around {
    let all = lines.iter().skip(1).fold(lines[0].area, |r, l| r.union(&l.area));
    let (w, h) = (p.width() as usize, p.height() as usize);
    let ring = outline(&padded(p, lines));
    let usual = middle(p, &ring);
    let most = ((w * h) / 8).min((all.w * all.h * 40.0) as usize);
    let fits = |i: usize| close(color(p, (i % w) as i32, (i / w) as i32), usual, 40);
    let mut owner = vec![0u32; w * h];
    // The largest area next to the text; letters can close off small ones.
    let (mut best, mut number, mut count) = (vec![], 0, 0);
    for start in ring.iter().map(|&(x, y)| y as usize * w + x as usize) {
        if owner[start] > 0 || !fits(start) {
            continue;
        }
        count += 1;
        owner[start] = count;
        let (mut area, mut next) = (vec![start], 0);
        while next < area.len() && area.len() <= most {
            let i = area[next];
            next += 1;
            for (n, side) in around(i % w, i / w, w, h) {
                if side && owner[n] == 0 && fits(n) {
                    owner[n] = count;
                    area.push(n);
                }
            }
        }
        if area.len() > best.len() {
            (best, number) = (area, count);
        }
    }
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for i in &best {
        (x0, y0, x1, y1) = (x0.min(i % w), y0.min(i / w), x1.max(i % w), y1.max(i / w));
    }
    let inside = |l: &&ocr::Line| {
        let edge: Vec<_> = padded(p, std::slice::from_ref(*l))[0].edges().collect();
        edge.iter().filter(|e| owner[e.1 as usize * w + e.0 as usize] == number).count() * 2 > edge.len()
    };
    let within = all.x >= x0 as f64 && all.y >= y0 as f64 && all.right() <= x1 as f64 && all.bottom() <= y1 as f64;
    let holds = !best.is_empty() && within && lines.iter().filter(inside).count() * 4 >= lines.len() * 3;
    // The white outline of letters on artwork, or the paper between drawings, fills little of its frame.
    let full = best.len() as f64 > 0.42 * ((x1 + 1).saturating_sub(x0) * (y1 + 1).saturating_sub(y0)) as f64;
    Around { holds, bubble: holds && full && best.len() <= most, open: best.len() > most, size: best.len() as f64 / (all.w * all.h) }
}

/// Splits text on artwork from a bubble right above or below it.
fn separate(p: &RgbaImage, mut lines: Vec<ocr::Line>) -> Vec<Vec<ocr::Line>> {
    // The same sound twice, in two joined bubbles side by side.
    if let [a, b] = &lines[..]
        && alike(&a.text, &b.text)
        && (a.area.x + a.area.w / 2.0 - b.area.x - b.area.w / 2.0).abs() > 0.3 * a.area.w.min(b.area.w)
        && !is_plain(p, &lines)
        && bursts(p, &padded(p, &lines)).is_some()
    {
        return lines.into_iter().map(|l| vec![l]).collect();
    }
    // Text that touches the border of a small bubble is not on artwork.
    if !is_plain(p, &lines) && !around_text(p, &lines).holds {
        // Letters on artwork can have a wide white outline, which is no bubble.
        let real = |part: &[ocr::Line]| {
            in_bubble(p, part) && {
                let around = around_text(p, part);
                around.bubble || around.open
            }
        };
        for k in (1..lines.len()).rev() {
            if real(&lines[..k]) || real(&lines[k..]) {
                let rest = lines.split_off(k);
                return vec![lines, rest];
            }
        }
    }
    vec![lines]
}

/// Reading a whole page can miss a small line. This looks around each text again, enlarged.
fn look_again(p: &RgbaImage, mut lines: Vec<ocr::Line>, language: &str) -> Vec<ocr::Line> {
    const SCALE: f64 = 2.0;
    for text in group(lines.clone()) {
        let (all, tall) = (text.iter().skip(1).fold(text[0].area, |r, l| r.union(&l.area)), line_height(&text));
        let near = Pixels::new(p, all.x - tall, all.y - 1.7 * tall, all.right() + tall, all.bottom() + 1.7 * tall);
        let (w, h) = ((near.x1 - near.x0 + 1) as u32, (near.y1 - near.y0 + 1) as u32);
        let part = imageops::crop_imm(p, near.x0 as u32, near.y0 as u32, w, h).to_image();
        let big = imageops::resize(&part, w * SCALE as u32, h * SCALE as u32, imageops::FilterType::CatmullRom);
        // The first reading is good enough if this one fails.
        for line in ocr::lines(&big, language, true).unwrap_or_default() {
            let a = line.area;
            let area = Rect {
                x: a.x / SCALE + near.x0 as f64,
                y: a.y / SCALE + near.y0 as f64,
                w: a.w / SCALE,
                h: a.h / SCALE,
            };
            // It has to belong to this text, be whole, and not be known already.
            let across = |b: &Rect| area.right().min(b.right()) - area.x.max(b.x);
            let down = |b: &Rect| area.bottom().min(b.bottom()) - area.y.max(b.y);
            let known = lines.iter().any(|l| across(&l.area) > 0.0 && down(&l.area) > 0.3 * area.h.min(l.area.h));
            let whole = a.x > 2.0 && a.y > 2.0 && a.right() < big.width() as f64 - 2.0 && a.bottom() < big.height() as f64 - 2.0;
            let alike = area.h > 0.6 * tall && area.h < 1.6 * tall && across(&all) > 0.7 * area.w;
            if !known && whole && alike && WORD.is_match(&line.text) {
                lines.push(ocr::Line { text: line.text, area });
            }
        }
    }
    lines
}

/// What is around these lines decides how they are taken off the page.
fn block_of(p: &RgbaImage, group: &[ocr::Line]) -> Block {
    let (w, h) = (p.width() as f64, p.height() as f64);
    let part = |b: &Pixels| {
        let (x, y) = (b.x0 as f64 / w, b.y0 as f64 / h);
        [x, y, (b.x1 - b.x0 + 1) as f64 / w, (b.y1 - b.y0 + 1) as f64 / h]
    };
    let all = group.iter().skip(1).fold(group[0].area, |r, l| r.union(&l.area));
    let pad = (line_height(group) * 0.2).max(2.0);
    let text = group.iter().map(|l| l.text.trim()).collect::<Vec<_>>().join(" ");
    let around = around_text(p, group);
    let short = text.split_whitespace().count() < 4;
    let even = is_plain(p, group) || around.bubble;
    let burst = short && !even && WORD.is_match(&text) && bursts(p, &padded(p, group)).is_some();
    let plain = even || burst;
    // The free space in a bubble is less than 20 times the text; SCRUB on a white wall has more.
    let alone = !even || (around.bubble && around.size > 20.0);
    Block {
        loose: alone && short,
        text,
        area: part(&Pixels::new(p, all.x - pad, all.y - pad, all.right() + pad, all.bottom() + pad)),
        lines: Some(padded(p, group).iter().map(part).collect()),
        line_height: line_height(group) / h,
        plain,
        ..Block::default()
    }
}

/// `p` is the page without its text, and `paint` the color around this text.
fn shape(original: &RgbaImage, p: &RgbaImage, block: &Block, paint: Option<Color>) -> &'static str {
    match paint {
        Some(paint) if crate::letter::Room::new(p, paint, block.rect(p), &[]).is_box => "box",
        Some(_) => "bubble",
        None if letters(original, block).clear => "art",
        None => "sign",
    }
}

/// The block for a text whose lines are known, and maybe the exact places of its letters in a bubble.
pub fn block(p: &RgbaImage, lines: &[ocr::Line], letters: Option<Vec<[f64; 4]>>) -> Block {
    let (mut block, mut empty) = (Block { drawn: true, ..block_of(p, lines) }, p.clone());
    if let Some(letters) = letters {
        (block.plain, block.exact, block.lines) = (true, true, Some(letters));
    }
    let paint = block.plain.then(|| blank(&mut empty, &block));
    block.shape = Some(shape(p, &empty, &block, paint).into());
    block
}

pub fn read(path: &Path, language: &str) -> Result<Vec<Block>> {
    let mut p = open(path)?;
    let lines = look_again(&p, ocr::lines(&p, language, false)?, language);
    let groups: Vec<_> = group(lines).into_iter().flat_map(|g| separate(&p, g)).collect();
    let mut blocks: Vec<Block> = groups.iter().map(|g| block_of(&p, g)).collect();
    // One of the same sounds can be read wrongly: ROLE among several ROLF.
    let texts: Vec<String> = blocks.iter().filter(|b| b.loose).map(|b| b.text.clone()).collect();
    for block in blocks.iter_mut().filter(|b| b.loose) {
        let times = |t: &str| texts.iter().filter(|o| *o == t).count();
        if let Some(usual) = texts.iter().filter(|t| alike(t, &block.text)).max_by_key(|t| times(t))
            && times(usual) > times(&block.text)
        {
            block.text = usual.clone();
        }
    }
    let original = p.clone();
    let colors: Vec<Option<Color>> = blocks.iter().map(|b| b.plain.then(|| blank(&mut p, b))).collect();
    for (block, paint) in blocks.iter_mut().zip(colors) {
        block.shape = Some(shape(&original, &p, block, paint).into());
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

    #[test]
    fn letters_on_artwork_are_removed() {
        // Black bars in a white outline, like letters, on a gray gradient.
        let bar = |x: u32, y: u32, more: u32| {
            (30 - more..70 + more).contains(&y) && (30..170).step_by(20).any(|l| (l - more..l + 6 + more).contains(&x))
        };
        let art = |x: u32| 120 + (x / 8) as u8;
        let mut p = RgbaImage::from_fn(200, 100, |x, y| {
            let v = if bar(x, y, 0) { 0 } else if bar(x, y, 3) { 255 } else { art(x) };
            image::Rgba([v, v, v, 255])
        });
        let block = Block { area: [0.12, 0.25, 0.76, 0.5], line_height: 0.4, ..Block::default() };
        assert_eq!(erase(&mut p, &[&block], &[]).inks, [[0; 3]]);
        let worst = p.enumerate_pixels().map(|(x, _, c)| (c.0[0] as i32 - art(x) as i32).abs()).max().unwrap();
        assert!(worst < 12, "{worst}");
    }

    #[test]
    fn text_over_a_bubble_does_not_smear_it() {
        // Left half: a white bubble. Right half: dark art. Letters cross the border.
        let bar = |x: u32, y: u32| (40..60).contains(&y) && (40..160).step_by(12).any(|l| (l..l + 4).contains(&x));
        let side = |x: u32| if x < 100 { 255 } else { 70 };
        let mut p = RgbaImage::from_fn(200, 100, |x, y| {
            let v = if bar(x, y) { 0 } else { side(x) };
            image::Rgba([v, v, v, 255])
        });
        let block = Block { area: [0.17, 0.36, 0.7, 0.28], line_height: 0.24, ..Block::default() };
        erase(&mut p, &[&block], &[(Rect { x: 10.0, y: 5.0, w: 20.0, h: 10.0 }, [255; 3])]);
        assert_eq!((p.get_pixel(54, 50).0[0], p.get_pixel(20, 50).0[0]), (255, 255));
        assert!(p.get_pixel(150, 50).0[0] < 90);
    }

    #[test]
    fn a_tight_bubble_stays_whole_and_keeps_its_border() {
        // A small white bubble with a black border on gray art; its two lines nearly touch the border.
        let at = |x: u32, y: u32| ((x as f64 - 150.0) / 62.0).powi(2) + ((y as f64 - 100.0) / 40.0).powi(2);
        let bar = |x: u32, y: u32| {
            [(78..94), (104..120)].iter().any(|r| r.contains(&y)) && (105..195).step_by(10).any(|l| (l..l + 4).contains(&x))
        };
        let mut p = RgbaImage::from_fn(300, 200, |x, y| {
            let edge = at(x, y);
            let v = if edge > 1.1 { 110 + (x % 7 * 9) as u8 } else if edge > 1.0 || bar(x, y) { 0 } else { 255 };
            image::Rgba([v, v, v, 255])
        });
        let row = |text: &str, y| ocr::Line { text: text.into(), area: Rect { x: 104.0, y, w: 92.0, h: 18.0 } };
        let lines = vec![row("YEAH,", 77.0), row("ME TOO.", 103.0)];
        assert_eq!(separate(&p, lines).len(), 1);
        let before = p.clone();
        let block = Block { area: [102.0 / 300.0, 74.0 / 200.0, 96.0 / 300.0, 50.0 / 200.0], plain: true, ..Block::default() };
        assert_eq!(blank(&mut p, &block), [255; 3]);
        for (x, y, c) in p.enumerate_pixels() {
            if at(x, y) > 1.0 {
                assert_eq!(c, before.get_pixel(x, y), "the border changed at {x} {y}");
            } else if at(x, y) < 0.8 {
                assert_eq!(c.0[0], 255, "a letter is left at {x} {y}");
            }
        }
    }

    #[test]
    fn marks_on_artwork_are_not_words() {
        let block = |text: &str| Block { text: text.into(), shape: Some("art".into()), ..Block::default() };
        assert!(block("BACK THEN").wanted(true) && !block("BACK THEN").wanted(false));
        assert!(!block("!? 1").wanted(true));
    }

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

    /// How the texts of the pages in the folder PAGES are understood.
    #[test]
    #[ignore]
    fn measure() {
        let mut pages: Vec<_> = std::fs::read_dir(std::env::var("PAGES").unwrap()).unwrap().map(|f| f.unwrap().path()).collect();
        pages.sort();
        for page in pages {
            let p = open(&page).unwrap();
            println!("== {}", page.file_name().unwrap().display());
            for g in group(look_again(&p, ocr::lines(&p, "en-US", false).unwrap(), "en-US")) {
                let text = g.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
                let a = around_text(&p, &g);
                println!("{:5} {:5} {:5} {:5} {:5.1} {} {}", is_plain(&p, &g), a.holds, a.bubble, bursts(&p, &padded(&p, &g)).is_some(), a.size, separate(&p, g).len(), text.chars().take(60).collect::<String>());
            }
        }
    }

    #[test]
    fn order_follows_the_reading_direction() {
        let block = |t: &str, x, y| Block { text: t.into(), area: [x, y, 0.2, 0.1], ..Block::default() };
        let page = vec![block("c", 0.1, 0.6), block("b", 0.1, 0.02), block("a", 0.7, 0.04)];
        let names = |ltr| reading_order(page.clone(), ltr).iter().map(|b| b.text.clone()).collect::<String>();
        assert_eq!((names(false).as_str(), names(true).as_str()), ("abc", "bac"));
    }
}
