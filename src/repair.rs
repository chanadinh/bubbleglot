//! Rebuilds artwork behind removed text from similar pieces of the art around
//! it (PatchMatch, from small to full size), so that lines and shading go on
//! where a plain fill would leave a blur.

type Pixel = [f32; 3];
/// Pieces are 7 by 7 pixels.
const R: i32 = 3;

struct Level {
    w: i32,
    h: i32,
    pixels: Vec<Pixel>,
    hole: Vec<bool>,
    /// Not art: bubbles. Never copied from, and not compared with.
    avoid: Vec<bool>,
}

struct Random(u32);

impl Random {
    fn next(&mut self, below: i32) -> i32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 % below.max(1) as u32) as i32
    }
}

impl Level {
    fn at(&self, x: i32, y: i32) -> usize {
        (y * self.w + x) as usize
    }

    fn half(&self) -> Level {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut small = Level { w, h, pixels: vec![], hole: vec![], avoid: vec![] };
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| self.at(2 * x + a, 2 * y + b));
            let mut mean = [0.0; 3];
            four.iter().for_each(|&i| (0..3).for_each(|c| mean[c] += self.pixels[i][c] / 4.0));
            small.pixels.push(mean);
            small.hole.push(four.iter().any(|&i| self.hole[i]));
            small.avoid.push(four.iter().any(|&i| self.avoid[i]));
        }
        small
    }

    /// Centers of pieces that are whole and real art.
    fn sources(&self) -> Vec<bool> {
        let bad: Vec<bool> = self.hole.iter().zip(&self.avoid).map(|(a, b)| a | b).collect();
        let mut good = vec![false; bad.len()];
        for (x, y) in (R..self.h - R).flat_map(|y| (R..self.w - R).map(move |x| (x, y))) {
            good[self.at(x, y)] = !(-R..=R).any(|b| (-R..=R).any(|a| bad[self.at(x + a, y + b)]));
        }
        good
    }

    /// How different two pieces are, or `most` once it is clear that they are worse.
    fn differ(&self, (tx, ty): (i32, i32), (sx, sy): (i32, i32), most: f32) -> f32 {
        let (mut sum, mut count) = (0.0, 0.0);
        for b in -R..=R {
            for a in -R..=R {
                let (x, y) = (tx + a, ty + b);
                if x < 0 || y < 0 || x >= self.w || y >= self.h {
                    continue;
                }
                let i = self.at(x, y);
                if self.avoid[i] {
                    continue;
                }
                let (p, q) = (self.pixels[i], self.pixels[self.at(sx + a, sy + b)]);
                // What is known counts for more than what was made up.
                let weight = if self.hole[i] { 1.0 } else { 3.0 };
                sum += weight * ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2));
                count += weight;
            }
            if sum > most * 147.0 {
                return f32::MAX;
            }
        }
        if count == 0.0 { 0.0 } else { sum / count }
    }

    /// Improves the hole, starting from `guess`: for each pixel near it, the piece that fits.
    fn improve(&mut self, guess: Option<(&[(i32, i32)], i32)>, random: &mut Random) -> Option<Vec<(i32, i32)>> {
        let good = self.sources();
        let all: Vec<(i32, i32)> =
            (0..self.h).flat_map(|y| (0..self.w).map(move |x| (x, y))).filter(|&(x, y)| good[self.at(x, y)]).collect();
        if all.len() < 60 {
            return None;
        }
        let near = |x: i32, y: i32| {
            (y - R..=y + R).any(|b| {
                (x - R..=x + R).any(|a| a >= 0 && b >= 0 && a < self.w && b < self.h && self.hole[self.at(a, b)])
            })
        };
        let targets: Vec<(i32, i32)> =
            (0..self.h).flat_map(|y| (0..self.w).map(move |x| (x, y))).filter(|&(x, y)| near(x, y)).collect();
        let is_good = |s: (i32, i32)| s.0 >= 0 && s.1 >= 0 && s.0 < self.w && s.1 < self.h && good[self.at(s.0, s.1)];
        let mut from: Vec<(i32, i32)> = vec![(-1, -1); good.len()];
        for &(x, y) in &targets {
            let i = self.at(x, y);
            from[i] = all[random.next(all.len() as i32) as usize];
            if let Some((small, w)) = guess {
                let h = small.len() as i32 / w;
                let s = small[((y / 2).min(h - 1) * w + (x / 2).min(w - 1)) as usize];
                let s = (2 * s.0 + x % 2, 2 * s.1 + y % 2);
                if is_good(s) {
                    from[i] = s;
                }
            }
        }
        if guess.is_some() {
            self.vote(&targets, &from, &vec![1.0; from.len()]);
        }
        let mut cost = vec![f32::MAX; from.len()];
        for round in 0..6 {
            for &(x, y) in &targets {
                let i = self.at(x, y);
                cost[i] = self.differ((x, y), from[i], f32::MAX);
            }
            for pass in 0..3 {
                let step = if pass % 2 == 0 { -1 } else { 1 };
                for n in 0..targets.len() {
                    let (x, y) = if step < 0 { targets[n] } else { targets[targets.len() - 1 - n] };
                    let i = self.at(x, y);
                    // The neighbors' pieces, moved along; then others further and further away.
                    let mut tries = vec![];
                    for (nx, ny) in [(x + step, y), (x, y + step)] {
                        if nx >= 0 && ny >= 0 && nx < self.w && ny < self.h {
                            let s = from[self.at(nx, ny)];
                            if s.0 >= 0 {
                                tries.push((s.0 + x - nx, s.1 + y - ny));
                            }
                        }
                    }
                    let (bx, by) = from[i];
                    let mut reach = self.w.max(self.h);
                    while reach > 1 {
                        tries.push((
                            bx + random.next(2 * reach + 1) - reach,
                            by + random.next(2 * reach + 1) - reach,
                        ));
                        reach /= 2;
                    }
                    for s in tries {
                        let inside = s.0 >= 0 && s.1 >= 0 && s.0 < self.w && s.1 < self.h;
                        if s != from[i] && inside && good[self.at(s.0, s.1)] {
                            let d = self.differ((x, y), s, cost[i]);
                            if d < cost[i] {
                                (from[i], cost[i]) = (s, d);
                            }
                        }
                    }
                }
            }
            // At the end the best pieces win, so that the result is sharp.
            let mut sorted: Vec<f32> = targets.iter().map(|&(x, y)| cost[self.at(x, y)]).collect();
            sorted.sort_by(f32::total_cmp);
            let usual = sorted[sorted.len() * if round < 4 { 3 } else { 1 } / 4].max(4.0);
            let weights: Vec<f32> = cost.iter().map(|d| (-d / usual).exp().max(1e-6)).collect();
            self.vote(&targets, &from, &weights);
        }
        Some(from)
    }

    /// Every pixel of the hole becomes the mean of what the pieces around it say.
    fn vote(&mut self, targets: &[(i32, i32)], from: &[(i32, i32)], weights: &[f32]) {
        let mut sums = vec![[0f32; 4]; self.pixels.len()];
        for &(x, y) in targets {
            let i = self.at(x, y);
            let s = from[i];
            for b in -R..=R {
                for a in -R..=R {
                    if x + a < 0 || y + b < 0 || x + a >= self.w || y + b >= self.h {
                        continue;
                    }
                    let t = self.at(x + a, y + b);
                    if self.hole[t] {
                        let weight = weights[i] * (-((a * a + b * b) as f32) / 6.0).exp();
                        let q = self.pixels[self.at(s.0 + a, s.1 + b)];
                        (0..3).for_each(|c| sums[t][c] += weight * q[c]);
                        sums[t][3] += weight;
                    }
                }
            }
        }
        for (pixel, s) in self.pixels.iter_mut().zip(sums).filter(|(_, s)| s[3] > 0.0) {
            *pixel = [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
        }
    }
}

/// Rebuilds the holes. They must already hold a rough fill to start from.
pub fn repair(pixels: &mut [Pixel], hole: &[bool], avoid: &[bool], w: usize, h: usize) {
    let places = places(hole, w, h);
    let done: Vec<(Place, Level)> = std::thread::scope(|scope| {
        let pixels = &*pixels;
        let work: Vec<_> = places
            .into_iter()
            .map(|place| scope.spawn(move || {
                let level = rebuild(cut(pixels, hole, avoid, w, &place));
                (place, level)
            }))
            .collect();
        work.into_iter().map(|w| w.join().unwrap()).collect()
    });
    for (place, level) in done {
        for (i, pixel) in level.pixels.into_iter().enumerate().filter(|(i, _)| level.hole[*i]) {
            let (x, y) = (place.x + i % place.w, place.y + i / place.w);
            if place.owns(x, y) {
                pixels[y * w + x] = pixel;
            }
        }
    }
}

/// A piece of the page around some holes.
pub struct Place {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    /// The holes themselves: left, top, right, bottom.
    inner: [usize; 4],
}

impl Place {
    pub fn owns(&self, x: usize, y: usize) -> bool {
        (self.inner[0]..=self.inner[2]).contains(&x) && (self.inner[1]..=self.inner[3]).contains(&y)
    }
}

/// Groups holes that are close together, and adds the art around them.
pub fn places(hole: &[bool], w: usize, h: usize) -> Vec<Place> {
    const CELL: usize = 20;
    let (cw, ch) = (w.div_ceil(CELL), h.div_ceil(CELL));
    let mut cells = vec![false; cw * ch];
    (0..w * h).filter(|&i| hole[i]).for_each(|i| cells[i / w / CELL * cw + i % w / CELL] = true);
    let mut found = vec![];
    for start in 0..cells.len() {
        if !cells[start] {
            continue;
        }
        cells[start] = false;
        let (mut group, mut next) = (vec![start], 0);
        while next < group.len() {
            let (x, y) = (group[next] % cw, group[next] / cw);
            next += 1;
            for ny in y.saturating_sub(1)..=(y + 1).min(ch - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(cw - 1) {
                    if std::mem::take(&mut cells[ny * cw + nx]) {
                        group.push(ny * cw + nx);
                    }
                }
            }
        }
        let xs = group.iter().map(|c| c % cw * CELL);
        let ys = group.iter().map(|c| c / cw * CELL);
        let (x0, y0) = (xs.clone().min().unwrap(), ys.clone().min().unwrap());
        let (x1, y1) = ((xs.max().unwrap() + CELL).min(w) - 1, (ys.max().unwrap() + CELL).min(h) - 1);
        let more = ((x1 - x0).max(y1 - y0) / 2).clamp(60, 160);
        let (x, y) = (x0.saturating_sub(more), y0.saturating_sub(more));
        found.push(Place { x, y, w: (x1 + more).min(w - 1) - x + 1, h: (y1 + more).min(h - 1) - y + 1, inner: [x0, y0, x1, y1] });
    }
    found
}

fn cut(pixels: &[Pixel], hole: &[bool], avoid: &[bool], w: usize, place: &Place) -> Level {
    let all = || (place.y..place.y + place.h).flat_map(move |y| (place.x..place.x + place.w).map(move |x| y * w + x));
    Level {
        w: place.w as i32,
        h: place.h as i32,
        pixels: all().map(|i| pixels[i]).collect(),
        hole: all().map(|i| hole[i]).collect(),
        avoid: all().map(|i| avoid[i]).collect(),
    }
}

fn rebuild(full: Level) -> Level {
    let mut levels = vec![full];
    while levels.len() < 5 && levels.last().unwrap().w.min(levels.last().unwrap().h) > 60 {
        let small = levels.last().unwrap().half();
        levels.push(small);
    }
    let mut random = Random(0x9E37_79B9);
    let mut guess: Option<(Vec<(i32, i32)>, i32)> = None;
    while let Some(mut level) = levels.pop() {
        let start = guess.as_ref().map(|(from, w)| (from.as_slice(), *w));
        guess = level.improve(start, &mut random).map(|from| (from, level.w));
        if levels.is_empty() {
            return level;
        }
    }
    unreachable!("the full size is always there")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_go_on_behind_the_text() {
        let (w, h) = (160, 120);
        let art = |x: usize, y: usize| if (x + y) % 16 < 5 { [40.0; 3] } else { [200.0; 3] };
        let hole: Vec<bool> = (0..w * h).map(|i| (60..95).contains(&(i % w)) && (45..70).contains(&(i / w))).collect();
        let mut pixels: Vec<Pixel> = (0..w * h).map(|i| if hole[i] { [150.0; 3] } else { art(i % w, i / w) }).collect();
        repair(&mut pixels, &hole, &vec![false; w * h], w, h);
        let holes: Vec<usize> = (0..w * h).filter(|&i| hole[i]).collect();
        let right = holes.iter().filter(|&&i| (pixels[i][0] - art(i % w, i / w)[0]).abs() < 50.0).count();
        assert!(right * 10 > holes.len() * 9, "{right} of {}", holes.len());
    }
}
