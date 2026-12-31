//! Reads text in a shape that the reader drew around it, for text that was missed on the page.
use crate::{
    ocr::{self, Line},
    page::{self, Block, Rect, WORD, around, islands, nested},
    sounds,
};
use anyhow::Result;
use image::{Rgba, RgbaImage, imageops};

const WHITE: Rgba<u8> = Rgba([255; 4]);

/// The drawn part of the page, with everything outside the shape in white.
struct Part {
    p: RgbaImage,
    x: f64,
    y: f64,
    inside: Vec<bool>,
}

/// Letters from the top, those beside each other in one list of pixels.
struct Rows {
    rows: Vec<Vec<usize>>,
    /// An area of one color holds them all.
    in_bubble: bool,
}

/// Whether a point, 0 to 1 on the page, is within the shape.
pub fn holds(shape: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    let sides = shape.iter().zip(shape.iter().cycle().skip(1));
    sides.filter(|(a, b)| (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0])).count() % 2 == 1
}

impl Part {
    fn new(p: &RgbaImage, shape: &[[f64; 2]]) -> Option<Part> {
        let size = [p.width() as f64, p.height() as f64];
        let edge = |n: usize| {
            let all = shape.iter().map(|at| (at[n] * size[n]).clamp(0.0, size[n]));
            (all.clone().fold(f64::INFINITY, f64::min).floor(), all.fold(0.0, f64::max).ceil())
        };
        let ((x, right), (y, bottom)) = (edge(0), edge(1));
        if !(right - x >= 8.0 && bottom - y >= 8.0) {
            return None;
        }
        let mut part = imageops::crop_imm(p, x as u32, y as u32, (right - x) as u32, (bottom - y) as u32).to_image();
        let at = |a: u32, b: u32| [(x + a as f64 + 0.5) / size[0], (y + b as f64 + 0.5) / size[1]];
        let inside: Vec<bool> = part.enumerate_pixels().map(|(a, b, _)| holds(shape, at(a, b))).collect();
        part.pixels_mut().zip(&inside).filter(|(_, inside)| !**inside).for_each(|(c, _)| *c = WHITE);
        Some(Part { p: part, x, y, inside })
    }

    /// The lines of its text, read enlarged, as small lettering is what gets missed.
    fn lines(&self, language: &str) -> Result<Vec<Line>> {
        let mut best = vec![];
        for p in [&self.without_art(), &self.p] {
            for exact in [false, true] {
                let lines = read_large(p, language, exact)?;
                // Art can be read as letters, so the first ones count more.
                if count(&lines) * 4 > count(&best) * 5 {
                    best = lines;
                }
            }
        }
        for l in &mut best {
            l.area = Rect { x: l.area.x + self.x, y: l.area.y + self.y, ..l.area };
        }
        best.sort_by(|a, b| a.area.y.total_cmp(&b.area.y));
        Ok(best)
    }

    /// Without dark lines that go on outside the shape, such as the border of a bubble.
    fn without_art(&self) -> RgbaImage {
        let (w, h) = (self.p.width() as usize, self.p.height() as usize);
        let mut p = self.p.clone();
        let dark = |p: &RgbaImage, i: usize| page::light(page::color(p, (i % w) as i32, (i / w) as i32)) < 140;
        let mut next: Vec<usize> = (0..w * h).filter(|&i| self.inside[i] && self.is_edge(i)).collect();
        while let Some(i) = next.pop() {
            if self.inside[i] && dark(&p, i) {
                p.put_pixel((i % w) as u32, (i / w) as u32, WHITE);
                next.extend(around(i % w, i / w, w, h).map(|n| n.0));
            }
        }
        p
    }

    fn is_edge(&self, i: usize) -> bool {
        let (w, h) = (self.p.width() as usize, self.p.height() as usize);
        around(i % w, i / w, w, h).any(|(n, side)| side && !self.inside[n])
    }

    /// The same part, larger.
    fn larger(&self) -> (Part, f64) {
        let scale = (1000 / self.p.width().max(self.p.height())).clamp(1, 4);
        let (w, h) = (self.p.width() * scale, self.p.height() * scale);
        let from = |i: u32| ((i / w / scale) * self.p.width() + i % w / scale) as usize;
        let part = Part {
            p: imageops::resize(&self.p, w, h, imageops::FilterType::CatmullRom),
            inside: (0..w * h).map(|i| self.inside[from(i)]).collect(),
            ..*self
        };
        (part, scale as f64)
    }

    /// The shapes of the letters, row by row from the top; each row is one list of pixels.
    /// A letter can touch the border of its bubble; wearing the ink down by some pixels parts them.
    fn rows(&self, worn: usize, most: (f64, f64)) -> Rows {
        let (w, h) = (self.p.width() as usize, self.p.height() as usize);
        let least = (w.min(h) as f64 * 0.1).max(5.0);
        let find = |dark: bool| {
            let light = |i: usize| page::light(page::color(&self.p, (i % w) as i32, (i / w) as i32));
            let ink: Vec<bool> = (0..w * h).map(|i| self.inside[i] && if dark { light(i) < 110 } else { light(i) > 150 }).collect();
            let mut core = ink.clone();
            for _ in 0..worn {
                core = (0..w * h).map(|i| core[i] && around(i % w, i / w, w, h).all(|(n, _)| core[n])).collect();
            }
            let mut all = islands(&core, w, h);
            // What goes on outside the shape is art.
            all.retain(|i| !i.iter().any(|&i| self.is_edge(i)));
            let mut taken = core;
            for island in &mut all {
                let mut from = 0;
                for _ in 0..worn {
                    let end = island.len();
                    for i in from..end {
                        for (n, _) in around(island[i] % w, island[i] / w, w, h) {
                            if ink[n] && !std::mem::replace(&mut taken[n], true) {
                                island.push(n);
                            }
                        }
                    }
                    from = end;
                }
            }
            all.retain(|i| frame(i, w).h >= least);
            all
        };
        let (mut black, mut white) = (find(true), find(false));
        // What surrounds several letters is their bubble. B and 8 have two holes as well, but small ones.
        let frames: Vec<Rect> = black.iter().chain(&white).map(|i| frame(i, w)).collect();
        let bubble = |i: &Vec<usize>| is_bubble(&frame(i, w), &frames);
        let bubbles: Vec<(bool, Rect)> = [(false, &black), (true, &white)].iter()
            .flat_map(|(light, all)| all.iter().filter(|i| bubble(i)).map(|i| (*light, frame(i, w)))).collect();
        // The letters of a bubble are what lies between its paper, so its border can not stick to them.
        let largest = |all: &[Vec<usize>]| all.iter().filter(|i| bubble(i)).max_by_key(|i| i.len()).cloned();
        let (dark_paper, light_paper) = (largest(&black), largest(&white));
        let between = |paper: Option<Vec<usize>>| (worn == 0).then(|| paper.map(|p| islands(&enclosed(&p, w, h), w, h))).flatten();
        black.retain(|i| !bubble(i));
        white.retain(|i| !bubble(i));
        match (between(light_paper), between(dark_paper)) {
            (Some(letters), _) => (black, white) = (letters, vec![]),
            (None, Some(letters)) => (black, white) = (vec![], letters),
            _ => {}
        }
        black.iter_mut().chain(&mut white).for_each(|i| i.sort_unstable());
        black.retain(|i| frame(i, w).h >= least);
        white.retain(|i| frame(i, w).h >= least);
        // Most of the ink is in letters, which gives their height and how thick they are.
        for all in [&mut black, &mut white] {
            let usual = |of: &dyn Fn(&Vec<usize>) -> f64| {
                let mut sizes: Vec<(f64, usize)> = all.iter().map(|i| (of(i), i.len())).collect();
                sizes.sort_by(|a, b| a.0.total_cmp(&b.0));
                let (half, mut sum) = (sizes.iter().map(|s| s.1).sum::<usize>() / 2, 0);
                sizes.iter().find(|s| { sum += s.1; sum > half }).map_or(0.0, |s| s.0)
            };
            let (tall, thick) = (usual(&|i| frame(i, w).h), usual(&|i| thickness(i, w)));
            // Pieces of a border are thin.
            all.retain(|i| thickness(i, w) > thick * 0.6);
            all.retain(|i| {
                let f = frame(i, w);
                f.h > tall * 0.26 && f.h < tall * most.0 && f.w < tall * most.1
            });
        }
        let size = |all: &[Vec<usize>]| all.iter().map(Vec::len).sum::<usize>();
        let inside = |inner: &[Vec<usize>], outer: &[Vec<usize>]| nested(inner, outer, w) * 2 > size(outer);
        let dark = inside(&black, &white) || size(&black) >= size(&white) && !inside(&white, &black);
        let mut all = if dark { black } else { white };
        all.sort_by(|a, b| frame(a, w).mid_y().total_cmp(&frame(b, w).mid_y()));
        let mut rows: Vec<Vec<usize>> = vec![];
        for island in all {
            let own = frame(&island, w);
            let beside = |row: &Vec<usize>| {
                let last = frame(row, w);
                last.bottom().min(own.bottom()) - last.y.max(own.y) > 0.5 * last.h.min(own.h)
            };
            match rows.last_mut().filter(|row| beside(row)) {
                Some(row) => row.extend(island),
                None => rows.push(island),
            }
        }
        // Specks of art above or below the letters.
        let mut inks: Vec<usize> = rows.iter().map(Vec::len).collect();
        inks.sort_unstable();
        let usual = inks.get(inks.len() / 2).copied().unwrap_or(0);
        rows.retain(|r| r.len() * 3 > usual);
        let middles = |b: &Rect| rows.iter().map(|r| frame(r, w)).all(|r| r.mid_x() > b.x && r.mid_x() < b.right() && r.mid_y() > b.y && r.mid_y() < b.bottom());
        let in_bubble = !rows.is_empty() && bubbles.iter().any(|(light, b)| *light == dark && middles(b));
        Rows { rows, in_bubble }
    }

    /// The rows beside each other, `tall` pixels high.
    fn in_a_row(&self, rows: &[Vec<usize>], tall: u32) -> RgbaImage {
        let w = self.p.width() as usize;
        let frames: Vec<Rect> = rows.iter().map(|r| frame(r, w)).collect();
        let high = frames.iter().map(|f| f.h).fold(0.0, f64::max);
        let gap = (high * 0.12).max(2.0);
        let wide: f64 = frames.iter().map(|f| f.w + gap).sum();
        let mut out = RgbaImage::from_pixel((wide + 2.0 * high) as u32, (high * 2.0) as u32, WHITE);
        let mut x = high;
        for (row, f) in rows.iter().zip(&frames) {
            let y = high * 0.5 + (high - f.h) / 2.0;
            for i in row {
                out.put_pixel((x + (i % w) as f64 - f.x) as u32, (y + (i / w) as f64 - f.y) as u32, Rgba([0, 0, 0, 255]));
            }
            x += f.w + gap;
        }
        let scale = tall as f64 / high;
        imageops::resize(&out, (out.width() as f64 * scale) as u32, 2 * tall, imageops::FilterType::Triangle)
    }
}

/// Whether this surrounds several letters, or only something that does, as the border of a bubble.
fn is_bubble(own: &Rect, all: &[Rect]) -> bool {
    let within = |a: &Rect, b: &Rect| a.x > b.x && a.y > b.y && a.right() < b.right() && a.bottom() < b.bottom();
    let inner: Vec<Rect> = all.iter().filter(|f| within(f, own)).copied().collect();
    let direct: Vec<&Rect> = inner.iter().filter(|a| !inner.iter().any(|b| within(a, b))).collect();
    match direct[..] {
        [] => false,
        [one] => is_bubble(one, &inner),
        [a, b] => a.h.max(b.h) > own.h * 0.5,
        _ => true,
    }
}

/// What is not paper but has paper on all four sides.
fn enclosed(paper: &[usize], w: usize, h: usize) -> Vec<bool> {
    let mut kind = vec![false; w * h];
    paper.iter().for_each(|&i| kind[i] = true);
    let (mut across, mut down) = (vec![(w, 0); h], vec![(h, 0); w]);
    for i in paper {
        let (x, y) = (i % w, i / w);
        across[y] = (across[y].0.min(x), across[y].1.max(x));
        down[x] = (down[x].0.min(y), down[x].1.max(y));
    }
    let within = |(from, to): (usize, usize), v: usize| from < v && v < to;
    (0..w * h).map(|i| !kind[i] && within(across[i / w], i % w) && within(down[i % w], i / w)).collect()
}

/// How many pixels of this there are for each one at its edge.
fn thickness(island: &[usize], w: usize) -> f64 {
    let all: std::collections::HashSet<usize> = island.iter().copied().collect();
    let edge = island.iter().filter(|&&i| ![i + 1, i.wrapping_sub(1), i + w, i.wrapping_sub(w)].iter().all(|n| all.contains(n))).count();
    island.len() as f64 / edge as f64
}

fn frame(island: &[usize], w: usize) -> Rect {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for i in island {
        (x0, y0, x1, y1) = (x0.min(i % w), y0.min(i / w), x1.max(i % w), y1.max(i / w));
    }
    Rect { x: x0 as f64, y: y0 as f64, w: (x1 + 1 - x0) as f64, h: (y1 + 1 - y0) as f64 }
}

fn read_large(p: &RgbaImage, language: &str, exact: bool) -> Result<Vec<Line>> {
    // Some white around it: text at the very edge is not read.
    let scale = (1600.0 / p.width().max(p.height()) as f64).clamp(1.0, 3.0);
    let (w, h) = ((p.width() as f64 * scale) as u32, (p.height() as f64 * scale) as u32);
    let mut large = RgbaImage::from_pixel(w + 80, h + 80, WHITE);
    imageops::overlay(&mut large, &imageops::resize(p, w, h, imageops::FilterType::CatmullRom), 40, 40);
    let mut lines = ocr::lines(&large, language, exact)?;
    for l in &mut lines {
        let a = l.area;
        l.area = Rect { x: (a.x - 40.0) / scale, y: (a.y - 40.0) / scale, w: a.w / scale, h: a.h / scale };
    }
    Ok(lines)
}

fn count(lines: &[Line]) -> usize {
    lines.iter().flat_map(|l| l.text.chars()).filter(|c| c.is_alphabetic()).count()
}

/// The part on which most of these readings agree. Art beside the letters adds others in front or behind.
fn common(texts: &[&str]) -> Option<String> {
    let times = |part: &str| texts.iter().filter(|t| t.contains(part)).count();
    let parts = texts.iter().flat_map(|t| {
        let at: Vec<usize> = t.char_indices().map(|c| c.0).chain([t.len()]).collect();
        let all = |from: usize| (from + 1..at.len()).map(move |to| (from, to));
        (0..at.len()).flat_map(all).map(|(from, to)| &t[at[from]..at[to]]).collect::<Vec<_>>()
    });
    let parts: Vec<&str> = parts.filter(|p| p.trim() == *p).collect();
    let mut best = *parts.iter().max_by_key(|p| times(p) * p.chars().count())?;
    // The first or last letter is missed in some of them.
    while let Some(more) = parts.iter().find(|p| p.chars().count() == best.chars().count() + 1 && p.contains(best) && times(p) * 5 >= times(best) * 2) {
        best = more;
    }
    Some(best.trim_matches(|c: char| !c.is_alphanumeric()).into())
}

/// The text in a shape with corners from 0 to 1. Its `text` is empty if it can not be read;
/// then the reader can still write a translation. None: there are no letters in it.
pub fn read(p: &RgbaImage, shape: &[[f64; 2]], language: &str) -> Result<Option<Block>> {
    let Some(part) = Part::new(p, shape) else { return Ok(None) };
    let lines = part.lines(language)?;
    let (large, scale) = part.larger();
    // How tall and wide a letter can be, compared with the others. The first one is often much larger.
    let limits = [(1.56, 2.08), (2.0, 3.5)];
    let sets: Vec<_> = limits.into_iter().flat_map(|most| (0..5).map(move |worn| (worn, most))).map(|(worn, most)| large.rows(worn, most)).collect();
    // Letters below each other are not read as a word, or only a few of them.
    let stacked = |s: &Rows| s.rows.len() > 2 && s.rows.len() > count(&lines);
    let is_word = lines.iter().any(|l| WORD.is_match(&l.text));
    if is_word && !sets.iter().take(1).any(stacked) {
        let block = page::block(p, &lines, None);
        let text = block.text.trim_start_matches(|c: char| !c.is_alphanumeric() && !"\"“'‘(.…¿¡".contains(c)).to_string();
        return Ok(Some(Block { text, ..block }));
    }
    let mut found: Vec<(String, usize)> = vec![];
    for (n, set) in sets.iter().enumerate().filter(|(_, s)| !s.rows.is_empty()) {
        // Both sizes are read well, but not always the same letters.
        for (tall, exact) in [(30, false), (30, true), (44, false), (44, true)] {
            let row = large.in_a_row(&set.rows, tall);
            let text: String = ocr::lines(&row, language, exact)?.iter().map(|l| l.text.to_uppercase()).collect::<Vec<_>>().join(" ");
            let text = text.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
            if WORD.is_match(&text) && !text.chars().any(|c| c.is_numeric()) {
                found.push((text, n));
            }
        }
    }
    let sound = found.iter().find_map(|(text, n)| Some((sounds::nearest(text)?.to_uppercase(), *n)));
    let usual = || {
        let texts: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
        let text = common(&texts)?;
        let place = found.iter().find(|f| f.0 == text).or(found.iter().find(|f| f.0.contains(&text)))?.1;
        Some((text, place))
    };
    let (text, n) = sound.or_else(usual).unwrap_or_default();
    let Some(Rows { rows, .. }) = sets.get(n).into_iter().chain(&sets).find(|s| !s.rows.is_empty()) else { return Ok(None) };
    let w = large.p.width() as usize;
    let at = |r: Rect| Rect { x: r.x / scale + part.x, y: r.y / scale + part.y, w: r.w / scale, h: r.h / scale };
    let lines: Vec<Line> = rows.iter().map(|r| Line { text: String::new(), area: at(frame(r, w)) }).collect();
    // Each letter in strips of three pixels, with the soft edge around them.
    let strips = || {
        let strip = |part: &[usize]| {
            let r = at(frame(part, w));
            let (x, y) = ((r.x - 2.0) / p.width() as f64, (r.y - 2.0) / p.height() as f64);
            [x, y, (r.w + 4.0) / p.width() as f64, (r.h + 4.0) / p.height() as f64]
        };
        let high = 3 * scale as usize;
        rows.iter().flat_map(|row| {
            let mut row = row.clone();
            row.sort_unstable();
            row.chunk_by(|a, b| a / w / high == b / w / high).map(strip).collect::<Vec<_>>()
        }).collect()
    };
    let block = page::block(p, &lines, sets.iter().any(|s| s.in_bubble).then(strips));
    // Nobody talks in stacked letters.
    Ok(Some(Block { loose: block.loose || lines.len() > 2 && !text.contains(' '), text, ..block }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Five letters below each other in a white bubble with a black border, on gray art.
    fn stacked(x: u32, y: u32) -> u8 {
        let edge = ((x as f64 - 100.0) / 30.0).powi(2) + ((y as f64 - 150.0) / 80.0).powi(2);
        let letter = (0..5).any(|n| (92..108).contains(&x) && (90 + n * 25..106 + n * 25).contains(&y));
        if edge > 1.2 { 90 + (x % 5 * 20) as u8 } else if edge > 1.0 || letter { 0 } else { 255 }
    }

    #[test]
    fn stacked_letters_are_found_in_a_loose_shape() {
        let p = RgbaImage::from_fn(200, 300, |x, y| Rgba([stacked(x, y), stacked(x, y), stacked(x, y), 255]));
        let shape: Vec<[f64; 2]> = (0..30).map(|n| n as f64 / 30.0 * std::f64::consts::TAU).map(|a| [0.5 + 0.24 * a.cos(), 0.5 + 0.34 * a.sin()]).collect();
        assert!(holds(&shape, [0.5, 0.5]) && !holds(&shape, [0.9, 0.5]));
        let (large, scale) = Part::new(&p, &shape).unwrap().larger();
        let Rows { rows, in_bubble } = large.rows(0, (2.0, 3.5));
        assert!(in_bubble);
        assert_eq!(rows.len(), 5);
        let first = frame(&rows[0], large.p.width() as usize);
        assert!((first.h / scale - 16.0).abs() < 2.0, "{first:?}");
        // A click is no shape.
        assert!(Part::new(&p, &[[0.5, 0.5], [0.501, 0.5], [0.5, 0.501]]).is_none());
    }

    #[test]
    fn readings_agree_on_the_letters() {
        assert_eq!(common(&["AFREEZE", "REEZE", "FREEZE!", "REEZE", "FREEZEN"]).unwrap(), "FREEZE");
        assert_eq!(common(&["HẾT", "HẾT"]).unwrap(), "HẾT");
        assert_eq!(common(&[]), None);
    }

    /// How often rough shapes around the same text are read. Needs MANGA_PAGE and MANGA_SHAPES, lines like
    /// `KNOCK 979 153 42 88`: the text, and the middle and half the size of the shape in pixels.
    #[test]
    #[ignore]
    fn rough_shapes_are_read() {
        let p = page::open(std::env::var("MANGA_PAGE").unwrap().as_ref()).unwrap();
        let size = [p.width() as f64, p.height() as f64];
        for line in std::env::var("MANGA_SHAPES").unwrap().lines() {
            let parts: Vec<&str> = line.split_whitespace().collect();
            let at: Vec<f64> = parts[1..].iter().map(|v| v.parse().unwrap()).collect();
            let mut read_as: Vec<String> = vec![];
            for n in 0..12 {
                let v = |k: usize| ((n * 7 + k * 13) as f64 * 1.7).sin(); // -1 to 1
                let shape: Vec<[f64; 2]> = (0..24)
                    .map(|k| {
                        let a = k as f64 / 24.0 * std::f64::consts::TAU;
                        let r = 1.05 + 0.12 * v(1) + 0.07 * (a * 3.0 + v(2) * 3.0).sin();
                        [(at[0] + 4.0 * v(3) + at[2] * r * a.cos()) / size[0], (at[1] + 5.0 * v(4) + at[3] * r * a.sin()) / size[1]]
                    })
                    .collect();
                read_as.push(read(&p, &shape, "en-US").unwrap().map_or("(nothing)".into(), |b| b.text));
            }
            let good = read_as.iter().filter(|t| **t == parts[0].replace('_', " ")).count();
            read_as.retain(|t| *t != parts[0].replace('_', " "));
            println!("{} {good} of 12; others {read_as:?}", parts[0]);
        }
    }
}
