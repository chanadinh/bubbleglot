//! Has FLUX redraw the art behind removed text, a patch at a time. Only the
//! pixels where letters were are taken from its picture.
use crate::repair;
use anyhow::{Context, Result, bail, ensure};
use image::{Rgba, RgbaImage, imageops};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const PROMPT: &str = "Remove all the bright magenta marks from this comic panel. \
Continue the drawing behind them naturally, in the same style, line work, colors and shading. \
There is no magenta and no lettering left. Speech bubbles stay where they are, empty. Everything else stays exactly the same.";
/// FLUX tends to copy letters that it can still see, so it gets marks in their place.
const MARK: Rgba<u8> = Rgba([255, 0, 255, 255]);

/// Draws one patch without its letters.
pub type Painter<'a> = dyn FnMut(&RgbaImage) -> Result<RgbaImage> + 'a;

/// One file to download. The addresses name exact versions, and the checksums prove them.
struct Part {
    file: &'static str,
    size: u64,
    from: &'static str,
    sha256: &'static str,
}

#[cfg(not(windows))]
const ENGINE: Part = Part {
    file: "engine.zip",
    size: 49_982_121,
    from: "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/sd-master-400a530-bin-Darwin-macOS-26.7.3-arm64.zip",
    sha256: "102e391f5a3cebfba1c31aa78d00bf3f26a6f5fcb013e5100797234af396a904",
};
// Vulkan runs on NVIDIA, AMD and Intel graphics.
#[cfg(windows)]
const ENGINE: Part = Part {
    file: "engine.zip",
    size: 23999917,
    from: "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1352-400a530/sd-master-400a530-bin-win-vulkan-x64.zip",
    sha256: "8deed846e8ca3d3aff009f64bbde37b23719b9484e8fd091382640bfecce694a",
};
const PARTS: [Part; 4] = [
    ENGINE,
    Part {
        file: "flux2-vae.safetensors",
        size: 168_120_878,
        from: "https://huggingface.co/black-forest-labs/FLUX.2-klein-4B/resolve/e7b7dc27f91deacad38e78976d1f2b499d76a294/vae/diffusion_pytorch_model.safetensors",
        sha256: "ca70d2202afe6415bdbcb8793ba8cd99fd159cfe6192381504d6c4d3036e0f04",
    },
    Part {
        file: "Qwen3-4B-Q4_0.gguf",
        size: 2_375_773_472,
        from: "https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/22c9fc8a8c7700b76a1789366280a6a5a1ad1120/Qwen3-4B-Q4_0.gguf",
        sha256: "92f4a83cdfe691b216a949f915e47f35f0ed85b833aa03490c719160ac5cdf7a",
    },
    Part {
        file: "flux-2-klein-4b-Q4_0.gguf",
        size: 2_460_378_560,
        from: "https://huggingface.co/leejet/FLUX.2-klein-4B-GGUF/resolve/3b1f5a9dc3abb32238b053aeb3d823c30afdacbd/flux-2-klein-4b-Q4_0.gguf",
        sha256: "d1023499ef3f2f82ff7c50e6778495195c1b6cc34835741778868428111f9ff4",
    },
];
const PROGRAM: &str = if cfg!(windows) { "sd-cli.exe" } else { "sd-cli" };

/// FLUX.2 klein, run by stable-diffusion.cpp, in the app's own folder.
pub struct Model {
    folder: PathBuf,
}

/// A program that comes with the system, without a console window on Windows.
fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

fn system(name: &str) -> PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(windows) if cfg!(windows) => Path::new(&windows).join("System32").join(format!("{name}.exe")),
        _ => Path::new("/usr/bin").join(name),
    }
}

/// Waits for a program, and ends it when the user presses Stop.
fn wait(mut child: Child, stop: &AtomicBool, mut each: impl FnMut()) -> Result<bool> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("stopped");
        }
        each();
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn checksum(file: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let mut file = std::fs::File::open(file)?;
    let mut piece = vec![0; 1 << 20];
    loop {
        match file.read(&mut piece)? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => hash.update(&piece[..n]),
        }
    }
}

fn length(file: &Path) -> u64 {
    file.metadata().map_or(0, |m| m.len())
}

impl Default for Model {
    fn default() -> Model {
        Model { folder: crate::data_dir().join("flux") }
    }
}

impl Model {
    pub fn installed(&self) -> bool {
        self.folder.join("engine").join(PROGRAM).exists()
            && PARTS.iter().skip(1).all(|p| length(&self.folder.join(p.file)) == p.size)
    }

    /// How much there is to download, in bytes.
    pub fn size() -> u64 {
        PARTS.iter().map(|p| p.size).sum()
    }

    /// Downloads what is missing. It can be stopped and goes on where it was.
    pub fn install(&self, stop: &AtomicBool, mut progress: impl FnMut(u64)) -> Result<()> {
        std::fs::create_dir_all(&self.folder)?;
        let mut before = 0;
        for part in &PARTS {
            let (file, half) = (self.folder.join(part.file), self.folder.join(format!("{}.part", part.file)));
            if length(&file) != part.size {
                if length(&half) < part.size {
                    let child = command(system("curl"))
                        .args(["-fsSL", "--retry", "5", "-C", "-", "-o"])
                        .arg(&half)
                        .arg(part.from)
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .context("could not start the download")?;
                    let arrived = wait(child, stop, || progress(before + length(&half)))?;
                    ensure!(arrived, "The download of FLUX broke off. Check the internet connection and try again.");
                }
                if checksum(&half)? != part.sha256 {
                    std::fs::remove_file(&half)?;
                    bail!("The file {} arrived damaged. Please try again.", part.file);
                }
                std::fs::rename(&half, &file)?;
            }
            before += part.size;
            progress(before);
        }
        let engine = self.folder.join("engine");
        std::fs::create_dir_all(&engine)?;
        let child = command(system("tar")).arg("-xf").arg(self.folder.join(ENGINE.file)).arg("-C").arg(&engine).spawn()?;
        ensure!(wait(child, stop, || ())? && self.installed(), "FLUX could not be unpacked.");
        Ok(())
    }

    /// Draws one patch without its letters.
    pub fn draw(&self, patch: &RgbaImage, stop: &AtomicBool) -> Result<RgbaImage> {
        // Short names inside its own folder: the engine may not cope with every letter in a path.
        let (before, after, log) = (self.folder.join("before.png"), self.folder.join("after.png"), self.folder.join("log.txt"));
        let _ = std::fs::remove_file(&after);
        std::fs::write(&before, png(patch)?)?;
        let output = std::fs::File::create(&log)?;
        let child = command(self.folder.join("engine").join(PROGRAM))
            .current_dir(&self.folder)
            .args(["--diffusion-model", PARTS[3].file, "--llm", PARTS[2].file, "--vae", PARTS[1].file])
            .args(["-r", "before.png", "-o", "after.png", "-p", PROMPT])
            .args(["--steps", "4", "--cfg-scale", "1", "--sampling-method", "euler", "--seed", "7", "--mmap"])
            .args(["-W", &patch.width().to_string(), "-H", &patch.height().to_string()])
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()
            .context("FLUX did not start")?;
        let done = wait(child, stop, || ())?;
        let drawn = image::open(&after);
        let _ = (std::fs::remove_file(&before), std::fs::remove_file(&after));
        match drawn {
            Ok(drawn) if done => Ok(drawn.to_rgba8()),
            _ => bail!("FLUX could not draw. Details are in {}", log.display()),
        }
    }
}

fn png(p: &RgbaImage) -> Result<Vec<u8>> {
    let mut bytes = std::io::Cursor::new(vec![]);
    p.write_to(&mut bytes, image::ImageFormat::Png)?;
    Ok(bytes.into_inner())
}

/// Where the redrawn art of a finished page is kept.
pub fn layer(result: &Path) -> PathBuf {
    let name = format!("{}.png", result.file_stem().unwrap_or_default().to_string_lossy());
    result.with_file_name(".art").join(name)
}

pub fn kept(result: &Path) -> Option<RgbaImage> {
    Some(image::open(layer(result)).ok()?.to_rgba8())
}

pub fn keep(result: &Path, art: &RgbaImage) -> Result<()> {
    let file = layer(result);
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    crate::save(&file, &png(art)?)
}

/// Puts redrawn art where letters were.
pub fn lay_over(p: &mut RgbaImage, layer: &RgbaImage, hole: &[bool], known: &[bool]) {
    if p.dimensions() != layer.dimensions() {
        return; // another picture with the same name
    }
    let (w, h) = (p.width() as i32, p.height() as i32);
    let near = |i: usize| {
        let (x, y) = (i as i32 % w, i as i32 / w);
        let all = (-2..=2).flat_map(|b| (-2..=2).map(move |a| (x + a, y + b)));
        all.into_iter().any(|(x, y)| x >= 0 && y >= 0 && x < w && y < h && hole[(y * w + x) as usize])
    };
    for (i, (c, new)) in p.pixels_mut().zip(layer.pixels()).enumerate() {
        if new.0[3] > 0 && (hole[i] || known[i] && near(i)) {
            let alpha = new.0[3] as f32 / 255.0;
            (0..3).for_each(|k| c.0[k] = (c.0[k] as f32 + alpha * (new.0[k] as f32 - c.0[k] as f32)).round() as u8);
        }
    }
}

/// A patch of the page, and its size for the model: multiples of 64, up to 0.4 megapixels.
struct Patch {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    wide: u32,
    high: u32,
}

fn patch(place: &repair::Place, w: u32, h: u32) -> Patch {
    let (pw, ph) = (place.w as f64, place.h as f64);
    let scale = (400_000.0 / (pw * ph)).sqrt().min(1.5);
    let size = |v: f64| ((v * scale / 64.0).ceil() as u32).max(4) * 64;
    let (wide, high) = (size(pw), size(ph));
    // Take in more of the page rather than stretch it.
    let start = |at: usize, had: usize, want: f64, most: u32| {
        let want = (want.round() as u32).min(most);
        let from = (at as i64 + (had as i64 - want as i64) / 2).clamp(0, (most - want) as i64);
        (from as u32, want)
    };
    let (x, pw) = start(place.x, place.w, wide as f64 / scale, w);
    let (y, ph) = start(place.y, place.h, high as f64 / scale, h);
    Patch { x, y, w: pw, h: ph, wide, high }
}

/// A clear picture as large as the page, with the new art where `hole` is. Where
/// a mark is left over, the page stays as it was.
/// `known` is false where nothing can be compared: letters and bubbles.
pub fn redraw(
    page: &RgbaImage, hole: &[bool], known: &[bool], painter: &mut Painter,
) -> Result<RgbaImage> {
    let (w, h) = page.dimensions();
    let mut layer = RgbaImage::new(w, h);
    let gray = is_gray(page);
    let mut marked = page.clone();
    marked.pixels_mut().zip(hole).filter(|(_, hole)| **hole).for_each(|(c, _)| *c = MARK);
    for place in repair::places(hole, w as usize, h as usize) {
        let part = patch(&place, w, h);
        let old = imageops::crop_imm(page, part.x, part.y, part.w, part.h).to_image();
        let sent = imageops::crop_imm(&marked, part.x, part.y, part.w, part.h).to_image();
        let sent = imageops::resize(&sent, part.wide, part.high, imageops::FilterType::CatmullRom);
        let new = imageops::resize(&painter(&sent)?, part.w, part.h, imageops::FilterType::Triangle);
        let cut = |all: &[bool]| -> Vec<bool> {
            (0..part.w * part.h).map(|i| all[((part.y + i / part.w) * w + part.x + i % part.w) as usize]).collect()
        };
        let (hole, known) = (cut(hole), cut(known));
        let matched = matched(&old, &new, &hole, &known);
        for (x, y, c) in matched.enumerate_pixels().filter(|(x, y, c)| c.0[3] > 0 && !is_marked(c, old.get_pixel(*x, *y))) {
            let (px, py) = (part.x + x, part.y + y);
            if place.owns(px as usize, py as usize) {
                let light = |c: &Rgba<u8>| (c.0[0] as u32 * 30 + c.0[1] as u32 * 59 + c.0[2] as u32 * 11) / 100;
                let c = if gray { Rgba([light(c) as u8, light(c) as u8, light(c) as u8, c.0[3]]) } else { *c };
                layer.put_pixel(px, py, c);
            }
        }
    }
    Ok(layer)
}

/// Whether a pixel is clearly more pink than the page was: something of a mark is left.
fn is_marked(new: &Rgba<u8>, old: &Rgba<u8>) -> bool {
    let pink = |c: &Rgba<u8>| c.0[0].min(c.0[2]) as i32 - c.0[1] as i32;
    pink(new) > pink(old).max(-20) + 30
}

/// Whether nearly all of the page is black, white and gray.
fn is_gray(page: &RgbaImage) -> bool {
    let colored = page.pixels().filter(|c| c.0[..3].iter().max().unwrap() - c.0[..3].iter().min().unwrap() > 24).count();
    colored * 100 < page.pixels().len()
}

/// Lines the new patch up with the old one and gives it the colors of the art around each letter.
fn matched(old: &RgbaImage, new: &RgbaImage, hole: &[bool], known: &[bool]) -> RgbaImage {
    let (w, h) = (old.width() as i32, old.height() as i32);
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let value = |p: &RgbaImage, x: i32, y: i32, c: usize| p.get_pixel(x as u32, y as u32).0[c] as f32;
    // Known pixels close to a letter.
    let near = soften(&hole.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), w, h, 8);
    let ring: Vec<(i32, i32)> = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|&(x, y)| known[at(x, y)] && near[at(x, y)] > 0.0 && x > 6 && y > 6 && x < w - 7 && y < h - 7)
        .collect();
    let differ = |(dx, dy): (i32, i32)| {
        ring.iter().step_by(3).map(|&(x, y)| (value(old, x, y, 1) - value(new, x + dx, y + dy, 1)).abs()).sum::<f32>()
    };
    let shifts = (-6..=6).flat_map(|y| (-6..=6).map(move |x| (x, y)));
    let (dx, dy) = shifts.min_by(|a, b| differ(*a).total_cmp(&differ(*b))).unwrap();
    let moved = |x: i32, y: i32, c: usize| value(new, (x + dx).clamp(0, w - 1), (y + dy).clamp(0, h - 1), c);

    let weight: Vec<f32> = known.iter().map(|&k| k as u8 as f32).collect();
    let mut result = RgbaImage::new(w as u32, h as u32);
    let mut colors = vec![[0f32; 3]; hole.len()];
    for c in 0..3 {
        let off: Vec<f32> = (0..hole.len())
            .map(|i| weight[i] * (value(old, i as i32 % w, i as i32 / w, c) - moved(i as i32 % w, i as i32 / w, c)))
            .collect();
        // Close by where there is something to compare with, further away where not.
        let mut change = vec![0f32; hole.len()];
        for reach in [40, 14] {
            let (sum, count) = (soften(&off, w, h, reach), soften(&weight, w, h, reach));
            for i in 0..change.len() {
                let trust = (count[i] * 6.0).min(1.0);
                let here = if count[i] > 1e-4 { sum[i] / count[i] } else { 0.0 };
                change[i] += trust * (here - change[i]);
            }
        }
        for i in 0..hole.len() {
            colors[i][c] = moved(i as i32 % w, i as i32 / w, c) + change[i];
        }
    }
    let edge = soften(&hole.iter().map(|&b| b as u8 as f32).collect::<Vec<_>>(), w, h, 1);
    for i in 0..hole.len() {
        let alpha = if hole[i] { 1.0 } else if known[i] { edge[i] } else { 0.0 };
        let [r, g, b] = colors[i].map(|v| v.round().clamp(0.0, 255.0) as u8);
        result.put_pixel(i as u32 % w as u32, i as u32 / w as u32, Rgba([r, g, b, (alpha * 255.0) as u8]));
    }
    result
}

/// The mean of the values within `reach`, twice over.
fn soften(values: &[f32], w: i32, h: i32, reach: i32) -> Vec<f32> {
    let mut values = values.to_vec();
    let mut pass = |count: i32, length: i32, step: usize, start: &dyn Fn(i32) -> usize| {
        for line in 0..count {
            let first = start(line);
            let row: Vec<f32> = (0..length as usize).map(|i| values[first + i * step]).collect();
            let mut sum: f32 = row.iter().take(reach as usize + 1).sum();
            for i in 0..length {
                values[first + i as usize * step] = sum / (2 * reach + 1) as f32;
                sum += if i + reach + 1 < length { row[(i + reach + 1) as usize] } else { 0.0 };
                sum -= if i >= reach { row[(i - reach) as usize] } else { 0.0 };
            }
        }
    };
    for _ in 0..2 {
        pass(h, w, 1, &|y| (y * w) as usize);
        pass(w, h, w as usize, &|x| x as usize);
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftover_marks_are_noticed() {
        let art = Rgba([214, 150, 90, 255]);
        assert!(is_marked(&Rgba([190, 70, 130, 255]), &art) && is_marked(&MARK, &art));
        assert!(!is_marked(&Rgba([120, 60, 40, 255]), &art) && !is_marked(&Rgba([250, 240, 235, 255]), &art));
    }

    #[test]
    fn a_shifted_and_tinted_redraw_still_fits() {
        let art = |x: i32, y: i32| (128.0 + 60.0 * ((x as f64) / 9.0).sin() + 50.0 * ((y as f64) / 7.0).cos()) as u8;
        let is_hole = |x: u32, y: u32| (90..150).contains(&x) && (80..110).contains(&y);
        let page = RgbaImage::from_fn(240, 200, |x, y| {
            let v = if is_hole(x, y) { 0 } else { art(x as i32, y as i32) };
            Rgba([v, v, v, 255])
        });
        let hole: Vec<bool> = (0..240 * 200).map(|i| is_hole(i % 240, i / 240)).collect();
        let known: Vec<bool> = hole.iter().map(|h| !h).collect();
        // The "model" draws the right art, two pixels to the side and a little darker.
        let new = RgbaImage::from_fn(240, 200, |x, y| {
            let v = art(x as i32 + 2, y as i32) - 12;
            Rgba([v, v, v, 255])
        });
        let layer = matched(&page, &new, &hole, &known);
        assert_eq!(layer.get_pixel(10, 10).0[3], 0);
        let worst = (90..150).flat_map(|x| (80..110).map(move |y| (x, y)));
        let worst = worst.map(|(x, y)| (layer.get_pixel(x, y).0[0] as i32 - art(x as i32, y as i32) as i32).abs()).max();
        assert!(worst.unwrap() < 20, "{worst:?}");
    }
}
