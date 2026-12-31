//! Small bubbles, often with spikes, whose letters are drawn across the border.
use crate::page::{close, color};
use image::{Rgba, RgbaImage};

const WHITE: [i32; 3] = [255; 3];

/// A sound in a small bubble: its letters, and where the bubble begins and ends in each row.
pub struct Burst {
    x0: i32,
    y0: i32,
    w: i32,
    letters: Vec<bool>,
    /// The text itself, inside this area.
    text: [i32; 4],
    middle: i32,
    /// Left and right border of each row.
    rows: Vec<[Border; 2]>,
    line: f64,
    /// How far the white edge around letters can hide the border.
    halo: i32,
}

/// Looks at one line of text, given with its left, top, right and bottom edge.
pub fn find(p: &RgbaImage, [left, top, right, bottom]: [i32; 4]) -> Option<Burst> {
    let (tall, wide) = ((bottom - top + 1) as f64, right - left + 1);
    let part = |f: f64| ((tall * f).round() as i32).max(1);
    // Letters can be larger than the area that was read.
    let (x0, x1) = ((left - part(0.7)).max(0), (right + part(0.7)).min(p.width() as i32 - 1));
    let (y0, y1) = ((top - part(0.12)).max(0), (bottom + part(0.12)).min(p.height() as i32 - 1));
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let paint = |x: i32, y: i32| color(p, x0 + x, y0 + y);
    let white = |x: i32, y: i32| close(paint(x, y), WHITE, 50);

    // Letters are thick and the border is thin: what is left after wearing the ink down is letters.
    let ink: Vec<bool> = (0..w * h).map(|i| paint(i % w, i / w).iter().sum::<i32>() < 380).collect();
    let thin = part(0.018);
    let square = |r: i32| (-r..=r).flat_map(move |dy| (-r..=r).map(move |dx| (dx, dy)));
    let inside = |x: i32, y: i32| (0..w).contains(&x) && (0..h).contains(&y);
    let core = |x: i32, y: i32| square(thin).all(|(dx, dy)| !inside(x + dx, y + dy) || ink[at(x + dx, y + dy)]);
    let mut letters = vec![false; ink.len()];
    // Solid black beside the text is art.
    let (from, to) = (left - x0 - part(0.1), right - x0 + part(0.1));
    for (y, x) in (top - y0..=bottom - y0).flat_map(|y| (from.max(0)..=to.min(w - 1)).map(move |x| (y, x))) {
        if core(x, y) {
            for (dx, dy) in square(thin + 1).filter(|(dx, dy)| inside(x + dx, y + dy)) {
                letters[at(x + dx, y + dy)] |= !white(x + dx, y + dy);
            }
        }
    }

    // Solid black that goes on beside the text is art as well.
    let mut next: Vec<usize> = (0..h).flat_map(|y| [at(from.max(0), y), at(to.min(w - 1), y)]).filter(|&i| letters[i]).collect();
    next.iter().for_each(|&i| letters[i] = false);
    while let Some(i) = next.pop() {
        for (dx, dy) in square(1) {
            let (x, y) = (i as i32 % w + dx, i as i32 / w + dy);
            if inside(x, y) && std::mem::take(&mut letters[at(x, y)]) {
                next.push(at(x, y));
            }
        }
    }

    // The thin ends of letters: small bits that touch one.
    let rows = top - y0 + part(0.1)..=bottom - y0 - part(0.1);
    let mut seen = letters.clone();
    for start in 0..seen.len() {
        if seen[start] || white(start as i32 % w, start as i32 / w) {
            continue;
        }
        seen[start] = true;
        let (mut bit, mut next, mut touches) = (vec![start], 0, false);
        while next < bit.len() {
            let (x, y) = (bit[next] as i32 % w, bit[next] as i32 / w);
            next += 1;
            for (dx, dy) in square(1).filter(|(dx, dy)| inside(x + dx, y + dy)) {
                let n = at(x + dx, y + dy);
                touches |= letters[n];
                if !seen[n] && !white(x + dx, y + dy) {
                    seen[n] = true;
                    bit.push(n);
                }
            }
        }
        let middle = bit[bit.len() / 2] as i32 % w;
        let among = bit.iter().all(|i| rows.contains(&(*i as i32 / w)));
        if touches && among && bit.len() < part(0.09).pow(2) as usize && (from..=to).contains(&middle) {
            bit.into_iter().for_each(|i| letters[i] = true);
        }
    }

    // From the middle of each row to both sides, through white and letters.
    let middle = (left + right) / 2 - x0;
    let run = part(0.07);
    let border = |y: i32, step: i32| {
        let (mut x, mut whites) = (middle, 0);
        while inside(x, y) {
            if letters[at(x, y)] {
                whites = 0;
            } else if white(x, y) {
                whites += 1;
            } else {
                // Close to the middle it is the tip of a letter.
                let near = (x - middle).abs() * 8 < wide;
                return (whites >= run && !near).then_some(x);
            }
            x += step;
        }
        None
    };
    let sides = [-1, 1].map(|step| {
        let mut seen: Vec<Option<i32>> = (0..h).map(|y| border(y, step)).collect();
        // A border goes on from row to row. A lone point is a speck, or art behind a letter.
        let known = seen.clone();
        for (y, x) in seen.iter_mut().enumerate() {
            let like = |o: &Option<i32>| o.zip(*x).is_some_and(|(a, b)| (a - b).abs() <= part(0.12));
            let area = &known[y.saturating_sub(part(0.06) as usize)..(y + part(0.06) as usize + 1).min(known.len())];
            if area.iter().filter(|o| like(o)).count() * 3 < area.len() * 2 {
                *x = None;
            }
        }
        seen
    });
    // Both sides have to show above and below the middle of the letters, where it is white as well.
    let few = part(0.06) as usize;
    let show = |rows: std::ops::Range<i32>| {
        sides.iter().all(|s| rows.clone().filter(|&y| s[y as usize].is_some()).count() >= few)
    };
    let room = |from: i32, step: i32| {
        (1..=part(0.05)).all(|n| {
            let y = from + n * step;
            let across = [-1, 0, 1].map(|k| (left + right) / 2 + k * wide / 10);
            let on = |x: i32| x >= 0 && y >= 0 && x < p.width() as i32 && y < p.height() as i32;
            across.into_iter().filter(|&x| on(x) && close(color(p, x, y), WHITE, 50)).count() >= 2
        })
    };
    if !show(0..h / 2) || !show(h / 2..h) || !room(top, -1) || !room(bottom, 1) {
        return None;
    }
    let edge = Edge::read(p, &sides, (x0, y0), tall);
    let dark = |x: i32, y: i32| inside(x, y) && paint(x, y).iter().sum::<i32>() < 380;
    let near_letter = |x: i32, y: i32, far: i32| (x - far..=x + far).any(|x| inside(x, y) && letters[at(x, y)]);
    let halo = part(0.16);
    let [left_side, right_side] = [0, 1].map(|n| {
        let (side, out) = (&sides[n], [-1.0, 1.0][n]);
        // Where the line itself can be seen for a while, and not just the end of the white around a letter.
        let line = |y: i32| side.get(y as usize).copied().flatten().filter(|&x| dark(x, y) || dark(x + out as i32, y));
        let step = |y: i32| line(y).zip(line(y + 1)).is_some_and(|(a, b)| (a - b).abs() <= part(0.04).max(2));
        let mut real = vec![false; h as usize];
        let mut from = 0;
        for y in 0..h {
            if line(y).is_none() {
                from = y + 1;
            } else if !step(y) {
                if y + 1 - from >= part(0.06).max(4) {
                    real[from as usize..=y as usize].fill(true);
                }
                from = y + 1;
            }
        }
        let mut found: Vec<Border> = side.iter().zip(&real).map(|(x, r)| if *r { Border::Seen(x.unwrap()) } else { Border::Unknown }).collect();
        let mut y = 0;
        while y < h {
            let end = (y..h).find(|&e| real[e as usize]).unwrap_or(h);
            if end > y && y > 0 && end < h {
                let (a, b) = (side[y as usize - 1].unwrap() as f64, side[end as usize].unwrap() as f64);
                let long = (end - y + 1) as f64;
                let straight = |y2: i32| a + (b - a) * (y2 - y + 1) as f64 / long;
                if (y..end).any(|y| near_letter(straight(y) as i32, y, halo)) {
                    for y2 in y..end {
                        found[y2 as usize] = Border::Hidden(straight(y2) + out * edge.line / 2.0 + out * edge.wave((y2 - y + 1) as f64 / long, long));
                    }
                }
            }
            y = end.max(y) + 1;
        }
        found
    });
    let rows = left_side.into_iter().zip(right_side).map(|(l, r)| [l, r]).collect();
    let text = [left - x0, top - y0, right - x0, bottom - y0];
    Some(Burst { x0, y0, w, letters, text, middle, rows, line: edge.line, halo })
}

/// Where a bubble ends in one row.
#[derive(Clone, Copy)]
enum Border {
    Seen(i32),
    /// Behind a letter: this is where it has to be drawn.
    Hidden(f64),
    Unknown,
}

/// How the border of a bubble looks where it can be seen.
struct Edge {
    line: f64,
    /// Rows from one spike or bump to the next; none if it is smooth.
    every: f64,
    /// How far spikes stick out. Below zero: round bumps, as of a cloud.
    deep: f64,
}

impl Edge {
    fn read(p: &RgbaImage, sides: &[Vec<Option<i32>>; 2], (x0, y0): (i32, i32), tall: f64) -> Edge {
        let on = |x: i32, y: i32| x >= 0 && y >= 0 && x < p.width() as i32 && y < p.height() as i32;
        let white = |x: i32, y: i32| on(x, y) && close(color(p, x, y), WHITE, 50);
        let h = sides[0].len();
        // The bubble goes on above and below the letters.
        let both = |y: &usize| sides[0][*y].is_some() && sides[1][*y].is_some();
        let mut runs: [Vec<Vec<f64>>; 2] = Default::default();
        let (mut lines, mut points) = (vec![], 0);
        for (start, step) in [((0..h).find(both), -1), ((0..h).rev().find(both), 1)] {
            let Some(start) = start else { continue };
            let mut middle = (sides[0][start].unwrap() + sides[1][start].unwrap()) / 2 + x0;
            let (mut found, mut y) = ([vec![], vec![]], start as i32 + y0);
            for _ in 0..(tall * 1.2) as i32 {
                if !white(middle, y) {
                    break;
                }
                let ends = [-1, 1].map(|s| (1..(tall * 2.5) as i32).map(|n| middle + n * s).find(|&x| !white(x, y)));
                let [Some(l), Some(r)] = ends else { break };
                for (x, s) in [(l, -1), (r, 1)] {
                    lines.push((0..12).take_while(|n| on(x + n * s, y) && !white(x + n * s, y)).count());
                }
                found[0].push(-l as f64);
                found[1].push(r as f64);
                middle = (l + r) / 2;
                y += step;
            }
            // It ends in a point, not in a curve.
            let width = |n: usize| found[0].len().checked_sub(n).map(|i| found[0][i] + found[1][i]);
            points += width((tall * 0.06) as usize + 1).is_some_and(|w| w < tall * 0.35) as usize;
            runs[0].push(std::mem::take(&mut found[0]));
            runs[1].push(std::mem::take(&mut found[1]));
        }
        let k = ((tall * 0.05) as usize).max(2);
        // Outward tips and inward corners: how sharp and how deep.
        let (mut tips, mut corners, mut length) = (vec![], vec![], 0);
        for run in runs.iter().flatten() {
            length += run.len();
            for (kind, sign) in [(&mut tips, 1.0), (&mut corners, -1.0)] {
                let mut last = None;
                for i in k..run.len().saturating_sub(k) {
                    let area = &run[i - k..=i + k];
                    let (a, b) = (sign * (run[i] - run[i - k]), sign * (run[i] - run[i + k]));
                    let top = area.iter().all(|x| sign * (run[i] - x) >= 0.0);
                    if top && a.min(b) > 0.15 * k as f64 && a + b > 0.7 * k as f64 && last.is_none_or(|l| i - l > k) {
                        kind.push(a.max(b).min(tall * 0.2));
                        last = Some(i);
                    }
                }
            }
        }
        lines.sort_unstable();
        let line = (lines.get(lines.len() / 2).copied().unwrap_or(2) as f64).clamp(1.5, (tall * 0.03).max(2.0));
        let round = corners.len() > 2 && corners.len() > tips.len() && points == 0;
        if points > 0 && tips.is_empty() {
            tips.push(tall * 0.12);
        }
        let (kind, sign) = if round { (corners, -1.0) } else { (tips, 1.0) };
        if kind.is_empty() {
            return Edge { line, every: f64::INFINITY, deep: 0.0 };
        }
        let deep = kind.iter().sum::<f64>() / kind.len() as f64;
        let every = (length as f64 / kind.len() as f64).clamp(tall * 0.25, tall * 0.6);
        Edge { line, every, deep: sign * deep.clamp(tall * 0.06, every * 0.35) }
    }

    /// How far out the border is, at this part (0 to 1) of a hidden piece.
    fn wave(&self, at: f64, long: f64) -> f64 {
        // A short piece is just joined.
        if long < self.every * 0.4 || self.every.is_infinite() {
            return 0.0;
        }
        let deep = self.deep.abs().min(long * 0.3);
        let count = (long / self.every).round().max(1.0);
        // Spikes have hollow curves between them, and bumps have corners.
        let from_tip = |s: f64| (2.0 * s.fract() - 1.0).powi(2);
        if self.deep > 0.0 { deep * from_tip(at * count + 0.5) } else { deep * (1.0 - from_tip(at * count)) }
    }
}

impl Burst {
    /// Removes the letters: white inside, more of the art outside, and the border where they hid it.
    pub fn clear(&self, p: &mut RgbaImage) {
        let old = p.clone();
        let h = self.rows.len() as i32;
        let is_letter = |x: i32, y: i32| (0..self.w).contains(&x) && self.letters[(y * self.w + x) as usize];
        // Letters often have a white edge, which has to go outside of the bubble.
        let far = self.halo / 3;
        let is_edge = |x: i32, y: i32| {
            is_letter(x, y) || [(0, 0), (0, -far), (0, far)].iter().any(|&(dx, dy)| {
                (0..h).contains(&(y + dy)) && (x + dx - far..=x + dx + far).any(|x| is_letter(x, y + dy))
            })
        };
        let [left, top, right, bottom] = self.text;
        for (y, sides) in self.rows.iter().enumerate() {
            let y = y as i32;
            let ends = [0, 1].map(|n| match sides[n] {
                Border::Seen(x) => Some((x, false)),
                Border::Hidden(x) => Some((x.round() as i32, true)),
                Border::Unknown => None,
            });
            let slack = 2 * self.line as i32 + 1;
            for x in 0..self.w {
                let side = (x > self.middle) as usize;
                let away = [-1, 1][side];
                // Rows without a border on this side: only the letters go.
                let outside = ends[side].map(|(end, hidden)| ((x - end) * away, hidden));
                let paint = match outside {
                    Some((d, true)) if d > 0 && is_edge(x, y) => {
                        // The art just beyond the letter.
                        let end = (0..).map(|n| x + n * away).find(|&x| !is_edge(x, y)).unwrap_or(x);
                        let from = (self.x0 + end + (end - x)).clamp(0, p.width() as i32 - 1);
                        *old.get_pixel(from as u32, (self.y0 + y) as u32)
                    }
                    Some((d, true)) if d <= 0 && (d > -2 * self.halo || (left..=right).contains(&x) && (top..=bottom).contains(&y)) => Rgba([255; 4]),
                    Some((d, false)) if d <= -slack && (left..=right).contains(&x) && (top..=bottom).contains(&y) => Rgba([255; 4]),
                    Some((d, false)) if d >= 0 => continue,
                    _ if is_letter(x, y) => Rgba([255; 4]),
                    _ => continue,
                };
                p.put_pixel((self.x0 + x) as u32, (self.y0 + y) as u32, paint);
            }
        }
        // The line, with a soft edge.
        for (y, side) in (0..h).flat_map(|y| [(y, 0), (y, 1)]) {
            let at = |y: i32| match self.rows.get(y as usize).map(|r| r[side]) {
                Some(Border::Hidden(x)) => Some(x),
                Some(Border::Seen(x)) => Some(x as f64 + [-0.5, 0.5][side] * self.line),
                _ => None,
            };
            let Border::Hidden(x) = self.rows[y as usize][side] else { continue };
            let (above, below) = (at(y - 1).unwrap_or(x), at(y + 1).unwrap_or(x));
            // From halfway to the row above to halfway to the row below.
            let (a, b) = ((x + above) / 2.0, (x + below) / 2.0);
            let (from, to) = (a.min(b).min(x) - self.line / 2.0, a.max(b).max(x) + self.line / 2.0);
            for px in from.floor() as i32..=to.ceil() as i32 {
                let covered = (to.min(px as f64 + 0.5) - from.max(px as f64 - 0.5)).clamp(0.0, 1.0);
                let place = (self.x0 + px, self.y0 + y);
                if covered > 0.0 && place.0 >= 0 && place.0 < p.width() as i32 {
                    let c = p.get_pixel_mut(place.0 as u32, place.1 as u32);
                    c.0[..3].iter_mut().for_each(|v| *v = (*v as f64 * (1.0 - covered)) as u8);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white bubble, pointed above and below, on gray, and thick bars across its border as letters.
    fn picture(letters: bool) -> RgbaImage {
        RgbaImage::from_fn(300, 300, |x, y| {
            let (dx, dy) = ((x as f64 - 150.0).abs(), (y as f64 - 150.0).abs());
            let bar = letters && (120..180).contains(&y) && (66..=234).contains(&x) && (x - 66) % 39 < 12;
            let edge = (dx / 78.0).max(dx / 156.0 + dy / 130.0);
            let v = if bar || (edge > 0.975 && edge <= 1.0) { 0 } else if edge < 1.0 { 255 } else { 150 };
            Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn letters_across_the_border_leave_a_whole_bubble() {
        let (mut p, wanted) = (picture(true), picture(false));
        find(&p, [66, 118, 234, 181]).expect("it is a bubble").clear(&mut p);
        let wrong = p.pixels().zip(wanted.pixels()).filter(|(a, b)| (a.0[0] as i32 - b.0[0] as i32).abs() > 60).count();
        assert!(wrong < 400, "{wrong} pixels are wrong");
        // Nothing leaks through the border.
        for y in 118..=181 {
            let dark = |mut xs: Box<dyn Iterator<Item = u32>>| xs.any(|x| p.get_pixel(x, y).0[0] < 100);
            assert!(dark(Box::new(40..150)) && dark(Box::new(150..260)), "no border at {y}");
        }
    }

    #[test]
    fn a_hidden_border_goes_on_as_spikes() {
        let edge = Edge { line: 2.0, every: 40.0, deep: 10.0 };
        let wave: Vec<f64> = (0..=80).map(|y| edge.wave(y as f64 / 80.0, 80.0)).collect();
        // It starts and ends on the border, with two spikes between.
        assert!(wave[0] < 0.01 && wave[80] < 0.01 && wave[40] < 0.01);
        assert!(wave[20] > 9.0 && wave[60] > 9.0);
        assert_eq!(edge.wave(0.5, 10.0), 0.0);
        assert_eq!(Edge { every: f64::INFINITY, ..edge }.wave(0.5, 80.0), 0.0);
    }

    #[test]
    fn letters_on_artwork_are_no_bubble() {
        let p = RgbaImage::from_fn(300, 300, |x, y| {
            let bar = |more: u32| (120 - more..180 + more).contains(&y) && (66..230).step_by(39).any(|l| (l - more..l + 12 + more).contains(&x));
            let v = if bar(0) { 0 } else if bar(5) { 255 } else { 150 };
            Rgba([v, v, v, 255])
        });
        assert!(find(&p, [66, 118, 234, 181]).is_none());
    }
}
