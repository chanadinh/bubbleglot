//! Remembers corrected lines and picks the ones that fit a new page.
use crate::{
    language::{self, Language},
    page::{Block, read},
};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Edit {
    pub folder: String,
    pub page: String,
    pub english: String,
    #[serde(alias = "vietnamese")]
    pub translation: String,
    /// Lines from before there was a choice are Vietnamese.
    #[serde(default = "first")]
    pub language: String,
    pub mood: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taught: bool,
}

fn first() -> String {
    language::ALL[0].code.into()
}

impl Edit {
    fn key(&self) -> (&str, &str, &str, &str) {
        (&self.folder, &self.page, &self.english, &self.language)
    }
}

/// Lines in all languages share one file, but only those in `language` are used.
pub struct Memory {
    pub file: PathBuf,
    pub language: &'static Language,
}

impl Memory {
    pub fn new(language: &'static Language) -> Memory {
        Memory { file: crate::data_dir().join("edits.json"), language }
    }
}

/// Folders such as Downloads hold all kinds of comics, not the chapters of one series.
pub fn is_loose(folder: &Path) -> bool {
    [dirs::home_dir(), dirs::download_dir(), dirs::desktop_dir(), dirs::document_dir()].iter().flatten().any(|l| l == folder)
}

fn words(text: &str) -> HashSet<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new("[a-z']+").unwrap());
    let text = text.to_lowercase();
    WORD.find_iter(&text).filter(|w| w.len() > 2).map(|w| w.as_str().into()).collect()
}

fn letters(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn alike(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    let all = a.union(b).count();
    if all == 0 { 0.0 } else { a.intersection(b).count() as f64 / all as f64 }
}

impl Memory {
    pub fn load(&self) -> Result<Vec<Edit>> {
        match std::fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} is damaged", self.file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
    }

    /// Newest last; a line that was learned before is replaced.
    fn change(&self, found: Vec<Edit>, forget: &[Edit]) -> Result<()> {
        let old = self.load()?;
        let mut edits = old.clone();
        edits.retain(|e| !found.iter().chain(forget).any(|f| f.key() == e.key()));
        edits.extend(found);
        if edits != old {
            crate::save(&self.file, &serde_json::to_vec_pretty(&edits)?)?;
        }
        Ok(())
    }

    /// Remembers the lines that no longer match what the model wrote.
    pub fn corrections(&self, page: &Path, blocks: &[Block]) -> Result<()> {
        let folder = page.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned();
        let name = page.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let known = self.load()?;
        let (mut found, mut forget) = (vec![], vec![]);
        for block in blocks {
            let (Some(draft), Some(new)) = (&block.draft, &block.new) else { continue };
            // A drawn text that could not be read has no English to learn from.
            if new.trim().is_empty() || block.text.is_empty() || block.keep {
                continue;
            }
            let edit = Edit {
                folder: folder.clone(),
                page: name.clone(),
                english: block.text.clone(),
                translation: new.clone(),
                language: self.language.code.into(),
                mood: block.mood.clone(),
                draft: Some(draft.new.clone()),
                taught: false,
            };
            if *new != draft.new || block.mood.as_ref() != Some(&draft.mood) {
                found.push(edit);
            } else if known.iter().any(|e| e.key() == edit.key() && e.draft == edit.draft) {
                forget.push(edit); // changed back to what the model wrote
            }
        }
        self.change(found, &forget)
    }

    /// Learned lines that fit this page: same series, taught on purpose, or similar.
    pub fn closest(&self, folder: &Path, texts: &[&str], most: usize) -> Result<Vec<Edit>> {
        let series = folder.parent().filter(|p| !is_loose(p));
        let page: Vec<_> = texts.iter().map(|t| words(t)).collect();
        let mut scored: Vec<(f64, usize, Edit)> = vec![];
        for (number, edit) in self.load()?.into_iter().enumerate().filter(|e| e.1.language == self.language.code) {
            let own = words(&edit.english);
            let mut score = page.iter().map(|w| alike(&own, w)).fold(0.0, f64::max);
            let place = Path::new(&edit.folder);
            if edit.taught {
                score += 0.3;
            }
            if place == folder {
                score += 0.5;
            } else if series.is_some() && place.parent() == series {
                score += 0.3; // another chapter of the same series
            }
            if score >= 0.3 {
                scored.push((score, number, edit));
            }
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
        scored.truncate(most);
        Ok(scored.into_iter().rev().map(|s| s.2).collect())
    }

    /// Learns "English = translation" lines from a text file.
    pub fn from_text(&self, file: &Path) -> Result<usize> {
        let text = std::fs::read(file)?;
        let text = String::from_utf8_lossy(&text);
        let pairs = text.trim_start_matches('\u{feff}').lines().filter_map(|l| l.split_once('='));
        self.teach(pairs.map(|(e, v)| (file.to_path_buf(), String::new(), e.trim().into(), v.trim().into())).collect())
    }

    /// Learns from the same pages in both languages.
    pub fn from_pages(&self, english: &Path, translated: &Path) -> Result<usize> {
        let (pages, others) = (crate::folder::find_pages(english)?, crate::folder::find_pages(translated)?);
        let stem = |p: &Path| p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        let named: Option<Vec<PathBuf>> =
            pages.iter().map(|p| others.iter().find(|o| stem(o) == stem(p)).cloned()).collect();
        let others = match named {
            Some(others) => others,
            None if pages.len() == others.len() => others,
            None => bail!("the folders don't match: {} English and {} {} pages", pages.len(), others.len(), self.language.name),
        };
        let mut lines = vec![];
        for (page, other) in pages.iter().zip(&others) {
            let speech = |path: &Path, language| -> Result<Vec<Block>> {
                Ok(read(path, language)?.into_iter().filter(|b| b.plain).collect())
            };
            let name = page.file_name().unwrap_or_default().to_string_lossy().into_owned();
            for (e, v) in pair_up(&speech(page, "en-US")?, &speech(other, self.language.read)?) {
                lines.push((english.to_path_buf(), name.clone(), e, v));
            }
        }
        self.teach(lines)
    }

    fn teach(&self, lines: Vec<(PathBuf, String, String, String)>) -> Result<usize> {
        let found: Vec<Edit> = lines
            .into_iter()
            // A name that stays the same teaches nothing.
            .filter(|(_, _, e, v)| !e.is_empty() && !v.is_empty() && letters(e) != letters(v))
            .map(|(folder, page, english, translation)| Edit {
                folder: folder.to_string_lossy().into_owned(),
                page,
                english,
                translation: translation.to_uppercase(),
                language: self.language.code.into(),
                mood: None,
                draft: None,
                taught: true,
            })
            .collect();
        let count = found.len();
        self.change(found, &[])?;
        Ok(count)
    }
}

/// Pairs the text of the same page in two languages by where it sits.
fn pair_up(english: &[Block], translated: &[Block]) -> Vec<(String, String)> {
    let mut found: Vec<Vec<&Block>> = vec![vec![]; english.len()];
    for block in translated {
        let [x, y, w, h] = block.area;
        let (x, y) = (x + w / 2.0, y + h / 2.0);
        let near = (english.iter().enumerate())
            .filter(|(_, e)| {
                let [ex, ey, ew, eh] = e.area;
                (ex - 0.02..=ex + ew + 0.02).contains(&x) && (ey - 0.02..=ey + eh + 0.02).contains(&y)
            })
            .map(|(i, e)| ((x - e.area[0] - e.area[2] / 2.0).abs() + (y - e.area[1] - e.area[3] / 2.0).abs(), i))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, i)) = near {
            found[i].push(block);
        }
    }
    (english.iter().zip(found))
        .filter(|(_, v)| !v.is_empty())
        .map(|(e, mut v)| {
            v.sort_by(|a, b| a.area[1].total_cmp(&b.area[1]));
            (e.text.clone(), v.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Draft;

    fn memory(name: &str) -> Memory {
        let file = std::env::temp_dir().join(format!("manga-test-{}-{name}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        Memory { file, language: language::find("vi") }
    }

    fn block(text: &str, new: &str, mood: &str) -> Block {
        let draft = Some(Draft { new: "CHÀO".into(), mood: "speech".into() });
        Block { text: text.into(), new: Some(new.into()), mood: Some(mood.into()), draft, ..Block::default() }
    }

    #[test]
    fn corrections_are_kept_once_and_can_be_undone() {
        let (m, page) = (memory("undo"), Path::new("/s/ch1/p1.png"));
        for _ in 0..2 {
            m.corrections(page, &[block("HI", "CHÀO CẬU", "speech"), block("YO", "CHÀO", "speech")]).unwrap();
        }
        let edits = m.load().unwrap();
        assert_eq!(edits.len(), 1);
        assert_eq!((edits[0].english.as_str(), edits[0].translation.as_str()), ("HI", "CHÀO CẬU"));
        m.corrections(page, &[block("HI", "CHÀO", "speech")]).unwrap();
        assert!(m.load().unwrap().is_empty());
        m.corrections(page, &[block("HI", "CHÀO", "happy")]).unwrap();
        assert_eq!(m.load().unwrap()[0].mood.as_deref(), Some("happy"));
        std::fs::remove_file(&m.file).unwrap();
    }

    #[test]
    fn only_fitting_lines_are_used() {
        let m = memory("closest");
        let edit = |folder: &str, english: &str, taught| Edit {
            folder: folder.into(), page: "1".into(), english: english.into(), translation: "X".into(),
            language: "vi".into(),
            mood: None, draft: None, taught,
        };
        let all = [("/s/one/ch1", "Good morning"), ("/s/one/ch2", "See you"), ("/s/two/ch1", "Run away"),
            ("/s/two/ch1", "Where are you going?")];
        let mut edits: Vec<Edit> = all.iter().map(|(f, e)| edit(f, e, false)).collect();
        edits.push(edit("/t.txt", "Thanks", true));
        m.change(edits, &[]).unwrap();
        let used = m.closest(Path::new("/s/one/ch1"), &["Where are you going now?"], 8).unwrap();
        let mut used: Vec<&str> = used.iter().map(|e| e.english.as_str()).collect();
        assert_eq!(used.last(), Some(&"Where are you going?"));
        used.sort();
        assert_eq!(used, ["Good morning", "See you", "Thanks", "Where are you going?"]);
        std::fs::remove_file(&m.file).unwrap();
    }

    #[test]
    fn learns_from_a_windows_text_file() {
        let m = memory("text");
        let file = std::env::temp_dir().join(format!("manga-test-{}.txt", std::process::id()));
        std::fs::write(&file, "\u{feff}Are you okay? = Có sao không?\r\nnothing here\r\nTom = Tom!\r\nHi = Chào\r\n").unwrap();
        assert_eq!(m.from_text(&file).unwrap(), 2);
        assert_eq!(m.load().unwrap()[0].translation, "CÓ SAO KHÔNG?");
        std::fs::remove_file(&file).unwrap();
        std::fs::remove_file(&m.file).unwrap();
    }

    #[test]
    fn languages_do_not_mix_and_old_lines_are_vietnamese() {
        let m = memory("mix");
        let old = r#"[{"folder":"/s/ch1","page":"1","english":"Hi","vietnamese":"CHÀO","mood":null}]"#;
        std::fs::write(&m.file, old).unwrap();
        let es = Memory { file: m.file.clone(), language: language::find("es") };
        es.corrections(Path::new("/s/ch1/1"), &[block("Hi", "HOLA", "speech")]).unwrap();
        let used = |m: &Memory| m.closest(Path::new("/s/ch1"), &["Hi"], 8).unwrap().iter().map(|e| e.translation.clone()).collect::<Vec<_>>();
        assert_eq!(used(&m), ["CHÀO"]);
        assert_eq!(used(&es), ["HOLA"]);
        std::fs::remove_file(&m.file).unwrap();
    }

    #[test]
    fn matches_bubbles_by_position() {
        let at = |t: &str, x, y| Block { text: t.into(), area: [x, y, 0.2, 0.1], ..Block::default() };
        let pairs = pair_up(
            &[at("One", 0.1, 0.1), at("Two", 0.6, 0.1)],
            &[at("hai", 0.62, 0.14), at("ba", 0.4, 0.8), at("một", 0.1, 0.1), at("nữa", 0.1, 0.13)],
        );
        assert_eq!(pairs, [("One".into(), "một nữa".into()), ("Two".into(), "hai".into())]);
    }
}
