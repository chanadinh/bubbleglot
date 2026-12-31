//! Works through a folder of pages. The originals are never changed.
use crate::{
    flux,
    language::Language,
    lasso,
    learn::Memory,
    letter::{self, Styles},
    model::{self, Settings},
    page::{self, Block, Draft},
    sounds,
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
        let on_art = |b: &Block| !b.plain && !b.keep && b.new.as_deref().is_some_and(|n| !n.trim().is_empty());
        let painted = flux::layer(&self.result).exists();
        self.done() && self.blocks().is_ok_and(|all| all.iter().any(|b| on_art(b) && (!painted || b.unpainted)))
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
    // What the reader drew around is missed again otherwise, and what they kept stays as it is.
    let before = if page.done() { page.blocks().unwrap_or_default() } else { vec![] };
    let mut blocks = page::read(&page.source, "en-US")?;
    for kept in before.iter().filter(|b| b.keep) {
        for b in blocks.iter_mut().filter(|b| covers(kept, b) || covers(b, kept)) {
            b.keep = true;
            (b.new, b.mood, b.draft) = (kept.new.clone(), kept.mood.clone(), kept.draft.clone());
        }
    }
    for block in before.into_iter().filter(|b| b.drawn) {
        blocks.retain(|b| !covers(&block, b));
        blocks.push(Block { moved: None, unpainted: false, ..block });
    }
    let mut blocks = page::reading_order(blocks, settings.left_to_right);
    // A drawn text that can not be read keeps the words of the reader.
    let wanted = |b: &Block| b.wanted(settings.outside) && !b.text.is_empty();
    let spoken: Vec<&Block> = blocks.iter().filter(|b| wanted(b)).collect();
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
        for (block, model::Said { new, mood, speaker }) in blocks.iter_mut().filter(|b| wanted(b)).zip(said) {
            block.draft = Some(Draft { new: new.clone(), mood: mood.clone() });
            (block.new, block.mood, block.speaker) = (Some(new), Some(mood), speaker);
        }
    }
    let report = letter::write(&page.source, &blocks, &page.result, styles, None)?;
    page.save_blocks(&blocks)?;
    let art = blocks.iter().filter(|b| !b.keep && !b.wanted(settings.outside)).map(|b| format!("left alone, on artwork: {}", b.text));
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
    let mut blocks = page.blocks()?;
    letter::write(&page.source, &blocks, &page.result, styles, Some(&mut painter))?;
    blocks.iter_mut().for_each(|b| b.unpainted = false);
    page.save_blocks(&blocks)
}

/// Whether the middle of `other` is within this block.
fn covers(block: &Block, other: &Block) -> bool {
    let ([x, y, w, h], o) = (block.area, other.area);
    let (mid_x, mid_y) = (o[0] + o[2] / 2.0, o[1] + o[3] / 2.0);
    mid_x > x && mid_x < x + w && mid_y > y && mid_y < y + h
}

/// Adds the text in a shape that the reader drew on a finished page, in place of what was found there before.
/// Returns its number, and why it has no translation if the model failed.
pub fn select(
    page: &Page, shape: &[[f64; 2]], settings: &Settings, styles: &Styles, memory: &Memory, stop: &AtomicBool,
) -> Result<(usize, Option<String>)> {
    let Some(mut block) = lasso::read(&page::open(&page.source)?, shape, "en-US")? else {
        bail!("There are no letters in that shape. Draw it a little wider around the text.");
    };
    let mut blocks = page.blocks()?;
    // The same sound is often on a page several times, and was read rightly there.
    let read = block.text.trim_matches(|c: char| !c.is_alphanumeric());
    let known = |b: &&Block| b.loose && !b.text.contains(' ') && sounds::near(read, &b.text);
    if let Some(same) = blocks.iter().find(|b| b.text == block.text).or_else(|| blocks.iter().find(known)) {
        block.text = same.text.clone();
    }
    let within = |b: &Block| lasso::holds(shape, [b.area[0] + b.area[2] / 2.0, b.area[1] + b.area[3] / 2.0]);
    if block.text.is_empty() && blocks.iter().any(|b| within(b) && !b.text.is_empty()) {
        bail!("No other text was found in that shape.");
    }
    blocks.retain(|b| !within(b) && !covers(&block, b));
    block.unpainted = !block.plain && flux::layer(&page.result).exists();
    let problem = if block.text.is_empty() { None } else { fill(page, &mut block, &blocks, settings, memory, stop) };
    let area = block.area;
    blocks.push(block);
    let blocks = page::reading_order(blocks, settings.left_to_right);
    letter::write(&page.source, &blocks, &page.result, styles, None)?;
    page.save_blocks(&blocks)?;
    Ok((blocks.iter().position(|b| b.area == area).unwrap_or(0), problem))
}

/// Translates one text, or returns why that failed.
fn fill(page: &Page, block: &mut Block, others: &[Block], settings: &Settings, memory: &Memory, stop: &AtomicBool) -> Option<String> {
    match translate_one(page, block, others, settings, memory, stop) {
        Ok(model::Said { new, mood, speaker }) => {
            block.draft = Some(Draft { new: new.clone(), mood: mood.clone() });
            (block.new, block.mood, block.speaker) = (Some(new), Some(mood), speaker);
            None
        }
        Err(error) => Some(format!("{error:#}")),
    }
}

fn translate_one(
    page: &Page, block: &Block, others: &[Block], settings: &Settings, memory: &Memory, stop: &AtomicBool,
) -> Result<model::Said> {
    // The same sound then has the same words.
    let same = others.iter().find(|b| b.text == block.text && b.new.as_deref().is_some_and(|n| !n.trim().is_empty()));
    if let Some(Block { new: Some(new), mood, speaker, .. }) = same {
        return Ok(model::Said { new: new.clone(), mood: mood.clone().unwrap_or("speech".into()), speaker: speaker.clone() });
    }
    let texts = [block.text.as_str()];
    let learned = memory.closest(page.source.parent().unwrap_or(Path::new("")), &texts, 8)?;
    let story = Story::load(page, settings.language());
    let before: Vec<Block> = others.iter().filter(|b| b.area[1] < block.area[1]).cloned().collect();
    let known = model::Known { names: story.names_in(&texts), people: story.people.clone(), before: story::last_lines(before) };
    let mut said = model::translate(settings, &[block], &learned, &known, stop, |_| {})?;
    Ok(said.remove(0))
}

/// Shows the original of one text, or its translation again.
/// Returns why it has no translation if it never had one and the model failed.
pub fn keep(
    page: &Page, number: usize, keep: bool, settings: &Settings, styles: &Styles, memory: &Memory, stop: &AtomicBool,
) -> Result<Option<String>> {
    let mut blocks = page.blocks()?;
    let mut block = blocks.get(number).context("That text is no longer there.")?.clone();
    block.keep = keep;
    let missing = !keep && !block.text.is_empty() && block.new.as_deref().is_none_or(|n| n.trim().is_empty());
    let problem = if missing { fill(page, &mut block, &blocks, settings, memory, stop) } else { None };
    block.unpainted |= !keep && !block.plain && flux::layer(&page.result).exists();
    blocks[number] = block;
    letter::write(&page.source, &blocks, &page.result, styles, None)?;
    page.save_blocks(&blocks)?;
    Ok(problem)
}

/// Takes a drawn text off the list again; the page then shows the original there.
pub fn unselect(page: &Page, number: usize, styles: &Styles) -> Result<()> {
    let mut blocks = page.blocks()?;
    if !blocks.get(number).is_some_and(|b| b.drawn) {
        bail!("That text is no longer there.");
    }
    blocks.remove(number);
    letter::write(&page.source, &blocks, &page.result, styles, None)?;
    page.save_blocks(&blocks)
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
