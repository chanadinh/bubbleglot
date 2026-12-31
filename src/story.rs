//! What is known about a story: its names, how people talk to each other, and what was said last.
//! It is kept next to the finished pages and goes on into the next chapter.
use crate::{
    folder::{self, Page},
    language::Language,
    learn, model,
    page::Block,
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Lines of the page before that are shown to the model. With more, small models copy them.
const BEFORE: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Story {
    pub names: Vec<String>,
    /// Who says what to whom, in the reader's words. A model that cannot see the pictures only guesses
    /// this, and a wrong guess would be carried on from page to page.
    pub people: Vec<String>,
    /// Words that the reader took off the list of names.
    pub never: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The words of a text, without marks.
fn words(text: &str) -> Vec<String> {
    let word = |w: &str| w.trim_end_matches("'S").trim_end_matches("'s").trim_matches('\'').to_string();
    text.replace('’', "'").split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-').map(word).filter(|w| !w.is_empty()).collect()
}

/// Whether this name is among the words of a text.
pub fn has(text: &str, name: &str) -> bool {
    let (text, name) = (words(&text.to_lowercase()), words(&name.to_lowercase()));
    !name.is_empty() && text.windows(name.len()).any(|w| w == name)
}

/// Text in capitals, written as in a book. Shown capitals, small models answer in capitals, and there they
/// misspell and mix up words that they know well in small letters.
pub fn calm(text: &str, names: &[String]) -> String {
    if text.chars().any(char::is_lowercase) || !text.chars().any(char::is_uppercase) {
        return text.into();
    }
    let (mut out, mut starts) = (String::new(), true);
    for word in text.split_inclusive(char::is_whitespace) {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        // E.R. and the like stay.
        let short = bare.contains('.') && bare.split('.').all(|part| part.chars().count() < 2);
        let first_person = bare == "I" || bare.starts_with("I'") || bare.starts_with("I’");
        for c in word.chars() {
            if short || !c.is_alphanumeric() || !(starts || first_person && c == 'I') {
                out.extend(if short { vec![c] } else { c.to_lowercase().collect() });
            } else {
                out.push(c);
            }
            starts &= !c.is_alphanumeric();
        }
        starts |= !short && word.trim_end().trim_end_matches(['"', '”', '\'']).ends_with(['.', '!', '?', '…']);
    }
    for name in names {
        if let Ok(small) = regex::Regex::new(&format!(r"(?i)\b{}\b", regex::escape(name))) {
            out = small.replace_all(&out, regex::NoExpand(name)).into_owned();
        }
    }
    out
}

impl Story {
    fn file(folder: &Path) -> PathBuf {
        folder.join("story memory.json")
    }

    /// The story of this page, or how it stood in the chapter before.
    pub fn load(page: &Page, language: &Language) -> Story {
        let read = |folder: &Path| -> Option<Story> { serde_json::from_slice(&std::fs::read(Story::file(folder)).ok()?).ok() };
        let Some(own) = page.result.parent() else { return Story::default() };
        read(own).or_else(|| read(&chapter_before(own, language)?)).unwrap_or_default()
    }

    pub fn save(&self, page: &Page) -> Result<()> {
        let Some(folder) = page.result.parent() else { return Ok(()) };
        crate::save(&Story::file(folder), &serde_json::to_vec_pretty(self)?)
    }

    /// Adds the names that a model found in these lines, as far as they can be right.
    pub fn add_names(&mut self, found: &[String], lines: &[&str]) {
        for name in found {
            let Some(name) = checked(name, lines) else { continue };
            if !self.names.iter().chain(&self.never).any(|n| same(n, &name)) {
                self.names.push(name);
            }
        }
    }

    /// What the reader wrote in place of the lists. Names that are gone do not come back.
    pub fn correct(&mut self, people: &[String], names: &[String]) {
        let clean = |all: &[String]| -> Vec<String> { all.iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect() };
        let (people, names) = (clean(people), clean(names));
        let holds = |all: &[String], name: &str| all.iter().any(|n| same(n, name));
        self.never.extend(self.names.iter().filter(|n| !holds(&names, n)).cloned());
        self.never.retain(|n| !holds(&names, n));
        (self.people, self.names) = (people, names);
    }

    pub fn names_in(&self, lines: &[&str]) -> Vec<String> {
        self.names.iter().filter(|n| lines.iter().any(|l| has(l, n))).cloned().collect()
    }
}

/// The results of the chapter before this one, when the chapters of a series share a folder.
fn chapter_before(own: &Path, language: &Language) -> Option<PathBuf> {
    let series = own.parent().filter(|p| !learn::is_loose(p))?;
    let ending = language.ending();
    let is_chapter = |p: &PathBuf| Story::file(p).exists() && p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&ending));
    let mut all: Vec<PathBuf> = std::fs::read_dir(series).ok()?.filter_map(|e| Some(e.ok()?.path())).filter(is_chapter).collect();
    all.retain(|p| folder::natural(p) < folder::natural(own));
    all.sort_by_cached_key(|p| folder::natural(p));
    all.pop()
}

/// Titles and kinds of places are translated, also next to a name.
const ORDINARY: [&str; 42] = [
    "doctor", "dr", "mr", "mrs", "ms", "miss", "sir", "madam", "professor", "teacher", "nurse", "captain", "boss", "king", "queen",
    "prince", "princess", "lord", "lady", "mom", "dad", "mother", "father", "brother", "sister", "grandma", "grandpa", "uncle", "aunt",
    "university", "hospital", "school", "college", "company", "city", "town", "street", "station", "the", "of", "god", "i",
];

/// A name as it is in the lines, written like Saito; none if it is not in them or is an ordinary word.
fn checked(name: &str, lines: &[&str]) -> Option<String> {
    let mut name = words(name);
    let ordinary = |w: &String| ORDINARY.contains(&w.to_lowercase().as_str());
    while name.first().is_some_and(ordinary) {
        name.remove(0);
    }
    while name.last().is_some_and(ordinary) {
        name.pop();
    }
    if name.is_empty() || name.len() > 3 || name.concat().chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return None;
    }
    let all: Vec<String> = lines.iter().flat_map(|l| words(l)).collect();
    if !lines.iter().any(|l| has(l, &name.join(" "))) {
        // Models drop a letter now and then: Iroku for Eiroku.
        let [word] = &name[..] else { return None };
        name = vec![all.iter().find(|w| w.chars().count() > 4 && nearly(&w.to_lowercase(), &word.to_lowercase()))?.clone()];
    }
    // Written small somewhere, it is a word like any other.
    if name.len() == 1 && all.iter().any(|w| same(w, &name[0]) && w.chars().all(|c| !c.is_uppercase())) {
        return None;
    }
    let title = |w: &String| {
        let mut letters = w.chars();
        letters.next().map(|c| c.to_uppercase().chain(letters.flat_map(char::to_lowercase)).collect::<String>())
    };
    Some(name.iter().filter_map(title).collect::<Vec<_>>().join(" "))
}

/// Whether two words differ by one letter that was left out or changed.
fn nearly(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    a.len().abs_diff(b.len()) < 2 && start + end + 1 >= a.len().max(b.len())
}

/// The last things that were said on the page before, in both languages. Corrections count.
pub fn before(page: &Page, language: &Language) -> Vec<model::Line> {
    let pages = page.source.parent().and_then(|f| folder::open(f, language).ok()).unwrap_or_default();
    let last = pages.iter().position(|p| p.source == page.source).and_then(|i| i.checked_sub(1)).map(|i| &pages[i]);
    last_lines(last.filter(|p| p.done()).and_then(|p| p.blocks().ok()).unwrap_or_default())
}

pub fn last_lines(blocks: Vec<Block>) -> Vec<model::Line> {
    let said = |b: Block| {
        let new = b.new.filter(|n| !b.loose && !b.keep && !n.trim().is_empty() && b.text.split_whitespace().count() > 1)?;
        Some(model::Line { english: b.text, new, speaker: b.speaker.unwrap_or_default() })
    };
    let mut lines: Vec<model::Line> = blocks.into_iter().filter_map(said).collect();
    lines.drain(..lines.len().saturating_sub(BEFORE));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_against_the_lines() {
        let lines = ["I'M SAITO FROM EIROKU.", "THE DOCTOR'S WITH Black Jack.", "What a nice day"];
        let mut story = Story { never: vec!["Jack".into()], ..Story::default() };
        let found = ["SAITO", "IROKU UNIVERSITY", "DOCTOR", "Tanaka", "Dr. Black Jack", "Day", "saito", "Jack"].map(String::from);
        story.add_names(&found, &lines);
        assert_eq!(story.names, ["Saito", "Eiroku", "Black Jack"]);
        assert_eq!(story.names_in(&["COME ON, SAITO!"]), ["Saito"]);
        assert!(has("SAITO'S HAT", "Saito") && !has("SAITOU", "Saito"));
    }

    #[test]
    fn capitals_are_written_as_in_a_book() {
        let names = ["Saito".to_string(), "Black Jack".into()];
        let calm = |t: &str| calm(t, &names);
        assert_eq!(calm("I'M SAITO. WHO AM I?! \"BLACK JACK\"..."), "I'm Saito. Who am I?! \"Black Jack\"...");
        assert_eq!(calm("...TAKE HIM TO THE E.R. NOW, SAITO'S HURT!"), "...Take him to the E.R. now, Saito's hurt!");
        assert_eq!(calm("ĐÂY LÀ SAITO. ĂN ĐI!"), "Đây là Saito. Ăn đi!");
        assert_eq!((calm("Already Fine"), calm("...?!")), ("Already Fine".into(), "...?!".into()));
    }

    #[test]
    fn the_reader_has_the_last_word() {
        let mut story = Story { names: vec!["Saito".into(), "Ice".into()], ..Story::default() };
        story.correct(&["Saito to the director: cháu/bác ".into(), " ".into()], &["Saito".into(), " Eiroku".into()]);
        assert_eq!((story.people.len(), story.people[0].as_str()), (1, "Saito to the director: cháu/bác"));
        story.add_names(&["ICE".into(), "MORI".into()], &["ICE, MORI!"]);
        assert_eq!(story.names, ["Saito", "Eiroku", "Mori"]);
        // Written again by hand, it is a name after all.
        story.correct(&[], &["Ice".into()]);
        assert_eq!((story.names, story.never), (vec!["Ice".to_string()], ["Saito", "Eiroku", "Mori"].map(String::from).to_vec()));
    }

    #[test]
    fn the_next_chapter_knows_the_names() {
        let dir = std::env::temp_dir().join(format!("manga-test-{}-story", std::process::id()));
        let vi = crate::language::find("vi");
        let page = |chapter: &str| Page {
            source: dir.join(chapter).join("1.png"),
            result: dir.join(format!("{chapter}-translate")).join("1.png"),
        };
        let known = |name: &str| Story { names: vec![name.into()], ..Story::default() };
        for (chapter, name) in [("ch 2", "Saito"), ("ch 9", "Sora"), ("ch 11", "Later")] {
            std::fs::create_dir_all(page(chapter).result.parent().unwrap()).unwrap();
            known(name).save(&page(chapter)).unwrap();
        }
        assert_eq!(Story::load(&page("ch 10"), vi), known("Sora"));
        assert_eq!(Story::load(&page("ch 2"), vi), known("Saito"));
        assert_eq!(Story::load(&page("ch 1"), vi), Story::default());
        // Emptied by the reader, it stays empty.
        Story::default().save(&page("ch 10")).unwrap();
        assert_eq!(Story::load(&page("ch 10"), vi), Story::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
