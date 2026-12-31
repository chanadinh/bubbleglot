//! Works through a folder of pages. The originals are never changed.
use crate::{
    flux,
    language::Language,
    learn::Memory,
    letter::{self, Styles},
    model::{self, Settings},
    page::{self, Block, Draft},
    story::{self, Story},
};
use anyhow::{Context, Result, bail};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub source: PathBuf,
    pub result: PathBuf,
}

impl Page {
    pub fn notes(&self) -> PathBuf {
        self.result.with_extension("json")
    }
    pub fn done(&self) -> bool {
        self.result.exists()
    }
    pub fn name(&self) -> String {
        self.source.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn blocks(&self) -> Result<Vec<Block>> {
        let text = std::fs::read(self.notes())?;
        serde_json::from_slice(&text).with_context(|| format!("{} has a typing mistake", self.notes().display()))
    }
    /// Whether FLUX still has to redraw art behind text on this page.
    pub fn needs_art(&self) -> bool {
        let on_art = |b: &Block| !b.plain && b.new.as_deref().is_some_and(|n| !n.trim().is_empty());
        self.done() && !flux::layer(&self.result).exists() && self.blocks().is_ok_and(|b| b.iter().any(on_art))
    }
    fn save_blocks(&self, blocks: &[Block]) -> Result<()> {
        crate::save(&self.notes(), &serde_json::to_vec_pretty(blocks)?)
    }
}

/// Sorts page2 before page10.
pub fn natural(path: &Path) -> Vec<(u8, u64, String)> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut parts: Vec<(u8, u64, String)> = vec![];
    let mut rest = name.as_str();
    while let Some(first) = rest.chars().next() {
        let digit = first.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digit).unwrap_or(rest.len());
        let (part, after) = rest.split_at(end);
        parts.push(if digit { (0, part.parse().unwrap_or(u64::MAX), part.into()) } else { (1, 0, part.into()) });
        rest = after;
    }
    parts
}

pub fn find_pages(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut pages: Vec<PathBuf> = std::fs::read_dir(folder)
        .with_context(|| format!("can't open {}", folder.display()))?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let kind = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            let hidden = p.file_name().unwrap_or_default().to_string_lossy().starts_with('.');
            ["png", "jpg", "jpeg", "webp"].contains(&kind.as_str()) && !hidden && p.is_file()
        })
        .collect();
    pages.sort_by_cached_key(|p| natural(p));
    Ok(pages)
}

/// The pages in a folder, and where their results go: page.jpg becomes page.png
/// in FOLDER-translate (or FOLDER-translate-es and so on), but both are kept if page.jpg and page.webp exist.
pub fn open(folder: &Path, language: &Language) -> Result<Vec<Page>> {
    let name = folder.file_name().context("choose a folder of pages, not a whole disk")?.to_string_lossy();
    let out = folder.with_file_name(format!("{name}{}", language.ending()));
    let files = find_pages(folder)?;
    if files.is_empty() {
        bail!("There are no PNG, JPG or WebP pages in “{name}”.");
    }
    let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let stems: Vec<String> = files.iter().map(|f| stem(f).to_lowercase()).collect();
    Ok((files.iter().zip(&stems))
        .map(|(file, own)| {
            let alone = stems.iter().filter(|s| *s == own).count() == 1;
            let base = if alone { stem(file) } else { file.file_name().unwrap().to_string_lossy().into_owned() };
            Page { source: file.clone(), result: out.join(format!("{base}.png")) }
        })
        .collect())
}

/// Reads, translates and draws one page. Returns remarks for the user.
pub fn translate(
    page: &Page, settings: &Settings, styles: &Styles, memory: &Memory, stop: &AtomicBool, progress: impl FnMut(usize, usize),
) -> Result<Vec<String>> {
    let mut progress = progress;
    let mut blocks = page::reading_order(page::read(&page.source, "en-US")?, settings.left_to_right);
    let spoken: Vec<&Block> = blocks.iter().filter(|b| b.wanted(settings.outside)).collect();
    if !spoken.is_empty() {
        let texts: Vec<&str> = spoken.iter().map(|b| b.text.as_str()).collect();
        let learned = memory.closest(page.source.parent().unwrap_or(Path::new("")), &texts, 8)?;
        let count = spoken.len();
        let language = settings.language();
        let mut story = Story::load(page, language);
        // Signs have names as well, but the sounds do not.
        let lines: Vec<&str> = spoken.iter().filter(|b| !b.loose).map(|b| b.text.as_str()).collect();
        // Without the names, the page can still be translated.
        let found = model::find_names(settings, &lines, stop).unwrap_or_default();
        story.add_names(&found, &lines);
        let known = model::Known { names: story.names_in(&texts), people: story.people.clone(), before: story::before(page, language) };
        let said = model::translate(settings, &spoken, &learned, &known, stop, |n| progress(n, count))?;
        if story != Story::default() {
            story.save(page)?;
        }
        for (block, model::Said { new, mood, speaker }) in blocks.iter_mut().filter(|b| b.wanted(settings.outside)).zip(said) {
            block.draft = Some(Draft { new: new.clone(), mood: mood.clone() });
            (block.new, block.mood, block.speaker) = (Some(new), Some(mood), speaker);
        }
    }
    let report = letter::write(&page.source, &blocks, &page.result, styles, None)?;
    page.save_blocks(&blocks)?;
    let art = blocks.iter().filter(|b| !b.wanted(settings.outside)).map(|b| format!("left alone, on artwork: {}", b.text));
    Ok(report.no_room.iter().map(|t| format!("no room for: {t}")).chain(art).collect())
}

/// Has FLUX redraw the art behind the text of a finished page.
/// `progress` gets the patch, how many patches there are, and the steps done.
pub fn paint(
    page: &Page, model: &flux::Model, styles: &Styles, stop: &AtomicBool, mut progress: impl FnMut(usize, usize, usize),
) -> Result<()> {
    let mut painter = |patch: &image::RgbaImage, number, count| {
        progress(number, count, 0);
        model.draw(patch, stop, |step| progress(number, count, step))
    };
    letter::write(&page.source, &page.blocks()?, &page.result, styles, Some(&mut painter))?;
    Ok(())
}

/// Draws a page again from its notes and learns from the corrections in them.
/// Returns the texts that did not fit.
pub fn redraw(page: &Page, blocks: &[Block], styles: &Styles, memory: &Memory) -> Result<Vec<String>> {
    let report = letter::write(&page.source, blocks, &page.result, styles, None)?;
    page.save_blocks(blocks)?;
    memory.corrections(&page.source, blocks)?;
    Ok(report.no_room)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language;

    #[test]
    fn pages_sort_naturally_and_keep_apart() {
        let dir = std::env::temp_dir().join(format!("manga-test-{}-folder", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["p10.png", "p2.JPG", "p1.webp", "p1.png", ".hidden.png", "notes.txt"] {
            std::fs::write(dir.join(name), "x").unwrap();
        }
        let pages = open(&dir, language::find("vi")).unwrap();
        let results: Vec<String> =
            pages.iter().map(|p| p.result.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(results, ["p1.png.png", "p1.webp.png", "p2.png", "p10.png"]);
        assert!(pages[0].result.parent().unwrap().to_string_lossy().ends_with("-folder-translate"));
        let spanish = open(&dir, language::find("es")).unwrap();
        assert!(spanish[0].result.parent().unwrap().to_string_lossy().ends_with("-folder-translate-es"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
