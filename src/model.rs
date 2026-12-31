//! Asks the Ollama model for the Vietnamese.
use crate::{learn::Edit, page::Block};
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use std::{
    io::{BufRead, BufReader},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub const MOODS: [&str; 9] =
    ["speech", "narration", "thought", "shout", "angry", "whisper", "nervous", "happy", "scary"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub address: String,
    pub model: String,
    /// Who is talking, and how they should sound.
    pub notes: String,
    pub left_to_right: bool,
    /// Also translate text on artwork, outside bubbles and boxes.
    pub outside: bool,
    /// FLUX in Draw Things redraws the art behind that text.
    pub flux: bool,
    /// Look for a new version when the app opens.
    pub updates: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { address: "http://127.0.0.1:11434".into(), model: "heretic".into(), notes: String::new(), left_to_right: false, outside: true, flux: false, updates: true }
    }
}

impl Settings {
    fn file() -> std::path::PathBuf {
        crate::data_dir().join("settings.json")
    }
    pub fn load() -> Settings {
        std::fs::read(Settings::file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> Result<()> {
        crate::save(&Settings::file(), &serde_json::to_vec_pretty(self)?)
    }
    fn url(&self, path: &str) -> String {
        let address = self.address.trim().trim_end_matches('/');
        let http = if address.contains("://") { "" } else { "http://" };
        format!("{http}{address}{path}")
    }
}

fn agent(wait: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(5)))
        .timeout_global(Some(wait))
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into()
}

fn unreachable(settings: &Settings) -> anyhow::Error {
    anyhow!("Can't reach Ollama at {}. Open the Ollama app, then try again.", settings.address)
}

pub fn models(settings: &Settings) -> Result<Vec<String>> {
    let mut reply =
        agent(Duration::from_secs(5)).get(settings.url("/api/tags")).call().map_err(|_| unreachable(settings))?;
    let tags: Value = reply.body_mut().read_json()?;
    let mut names: Vec<String> = (tags["models"].as_array().into_iter().flatten())
        .filter_map(|m| m["name"].as_str())
        .map(|n| n.trim_end_matches(":latest").into())
        .collect();
    names.sort();
    Ok(names)
}

/// Takes the model out of memory, to make room for another one.
pub fn unload(settings: &Settings) {
    let body = json!({"model": settings.model, "keep_alive": 0});
    let _ = agent(Duration::from_secs(20)).post(settings.url("/api/generate")).send_json(body);
}

fn prompt(blocks: &[&Block], learned: &[Edit], notes: &str) -> String {
    // Short instructions work best: with more rules and examples, small models
    // copied the examples into the page.
    let mut out = String::from(
        "You translate comics into Vietnamese. The lines are one page, in reading order.\n\
         Write the Vietnamese that people really say out loud, not word for word. Keep exactly \
         what each line says. Use particles such as đấy, nhé, mà, à, hả where natural. \
         Never use 'bạn' for 'you'. Keep it short; keep ... ! ?\n",
    );
    if !learned.is_empty() {
        out += "Earlier lines, corrected by the reader. Follow their tone, pronouns and word \
                choices, but translate only the page below:\n";
        for e in learned {
            let mood = match e.mood.as_deref() {
                None | Some("speech" | "narration") => String::new(),
                Some(mood) => format!(" [{mood}]"),
            };
            out += &format!("- {} -> {}{mood}\n", e.english, e.vietnamese);
        }
    }
    // After the examples, so that these notes win where the two disagree.
    let notes = if notes.trim().is_empty() { "friends and classmates call each other tớ/cậu." } else { notes.trim() };
    out += &format!(
        "Keep the names of people and places as they are in English, unless the notes say \
         otherwise. Notes on who is talking and how: {notes}\n"
    );
    // Naming the speaker and the meaning first gives clearly better Vietnamese.
    out += "For each line first write speaker (who talks to whom, and the pronouns they use in \
            Vietnamese), then meaning (what the line really says, in plain English, with idioms \
            explained), then vietnamese, then mood (speech, unless the voice clearly changes).\n\n";
    let lines: Vec<String> = blocks.iter().enumerate().map(|(i, b)| format!("{}. {}", i + 1, b.text)).collect();
    out + &lines.join("\n")
}

fn check_mood(mood: &str, new: &str, shape: &str, loud: bool) -> String {
    let mood = match mood {
        "speech" if shape == "box" => "narration",
        "narration" if shape == "bubble" => "speech", // captions are boxes; a bubble is someone talking
        other => other,
    };
    // Big letters with ! are shouting, even when the model says plain speech.
    if mood == "speech" && loud && new.contains('!') { "shout" } else { mood }.into()
}

/// The new words and the mood for each block. `progress` gets the number of lines done.
pub fn translate(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], stop: &AtomicBool, mut progress: impl FnMut(usize),
) -> Result<Vec<(String, String)>> {
    let count = blocks.len();
    let text = json!({"type": "string"});
    let format = json!({
        "type": "object", "required": ["translations"],
        "properties": {"translations": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {
                "type": "object", "required": ["speaker", "meaning", "vietnamese", "mood"],
                "properties": {"speaker": text, "meaning": text, "vietnamese": text,
                               "mood": {"type": "string", "enum": MOODS}}}}}});
    let mut tries = 0;
    let answer = loop {
        // Now and then a model gets stuck and writes one line into every bubble. Then it starts over.
        let mut is_stuck = false;
        let answer = chat(settings, prompt(blocks, learned, &settings.notes), format.clone(), 0.3, stop, |answer| {
            progress(answer.matches("\"mood\"").count());
            is_stuck = stuck(answer, blocks);
            !is_stuck
        })?;
        tries += 1;
        if !is_stuck {
            break answer;
        }
        if tries == 4 {
            bail!("the model keeps repeating itself on this page; try again, or choose another model in Options");
        }
    };
    let mut said = finish(&answer, blocks)?;
    // A failed second try must not lose the page.
    match no_english(settings, blocks, learned, &mut said, stop) {
        Err(_) if stop.load(Ordering::Relaxed) => bail!("stopped"),
        _ => Ok(said),
    }
}

/// Whether an unfinished answer repeats a line, or has one that is far too long.
fn stuck(answer: &str, blocks: &[&Block]) -> bool {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""vietnamese":\s*"((?:[^"\\]|\\.)*)"#).unwrap());
    let lines: Vec<(&str, &str)> =
        LINE.captures_iter(answer).zip(blocks).map(|(c, b)| (c.get(1).unwrap().as_str(), b.text.as_str())).collect();
    let Some((&(new, english), before)) = lines.split_last() else { return false };
    let length = new.chars().count();
    length > english.chars().count() * 3 + 40 || (length > 20 && before.iter().any(|l| l.0 == new && l.1 != english))
}

/// Sends one question and returns the answer. `each` sees the answer as it grows, and ends it with false.
fn chat(settings: &Settings, question: String, format: Value, temperature: f64, stop: &AtomicBool, mut each: impl FnMut(&str) -> bool) -> Result<String> {
    let body = json!({
        "model": settings.model, "stream": true, "think": false,
        "messages": [{"role": "user", "content": question}],
        "options": {"temperature": temperature, "num_ctx": 8192},
        "format": format,
    });
    let mut reply = agent(Duration::from_secs(1800))
        .post(settings.url("/api/chat"))
        .send_json(&body)
        .map_err(|_| unreachable(settings))?;
    if !reply.status().is_success() {
        let said = reply.body_mut().read_to_string().unwrap_or_default();
        let said = serde_json::from_str::<Value>(&said).ok().and_then(|v| v["error"].as_str().map(String::from)).unwrap_or(said);
        bail!("Ollama: {said}");
    }
    // Reading piece by piece shows progress, and leaving early also stops the model.
    let mut answer = String::new();
    for line in BufReader::new(reply.body_mut().as_reader()).lines() {
        if stop.load(Ordering::Relaxed) {
            bail!("stopped");
        }
        let piece: Value = serde_json::from_str(&line?).context("Ollama sent an unreadable reply")?;
        if let Some(error) = piece["error"].as_str() {
            bail!("Ollama: {error}");
        }
        answer += piece["message"]["content"].as_str().unwrap_or("");
        if !each(&answer) {
            break;
        }
    }
    Ok(answer)
}

#[derive(Deserialize)]
struct Answer {
    translations: Vec<Said>,
}
#[derive(Deserialize)]
struct Said {
    vietnamese: String,
    mood: String,
}

fn finish(answer: &str, blocks: &[&Block]) -> Result<Vec<(String, String)>> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+[.)]\s*|\[[^\]]*\]\s*").unwrap());
    let answer: Answer = serde_json::from_str(answer).map_err(|_| anyhow!("the model gave an unusable answer; try again"))?;
    let mut said: Vec<(String, String)> = (answer.translations.into_iter())
        .map(|s| (MARKS.replace_all(&s.vietnamese, "").trim().to_uppercase(), s.mood))
        .collect();
    if said.len() != blocks.len() || said.iter().any(|s| s.0.is_empty()) {
        bail!("the model skipped a line; try again");
    }
    // A mood on most of the page is not a change of voice, so its font would say nothing.
    let given: Vec<String> = said.iter().map(|s| s.1.clone()).collect();
    for (_, mood) in &mut said {
        let same = given.iter().filter(|m| *m == mood).count();
        if !MOODS.contains(&mood.as_str()) || (given.len() > 3 && same * 2 > given.len()) {
            *mood = "speech".into();
        }
    }
    let mut heights: Vec<f64> = blocks.iter().map(|b| b.line_height).collect();
    heights.sort_by(f64::total_cmp);
    let usual = heights[heights.len() / 2];
    Ok((said.into_iter().zip(blocks))
        .map(|((new, mood), b)| {
            let mood = check_mood(&mood, &new, b.shape.as_deref().unwrap_or("bubble"), b.line_height > usual * 1.35);
            (new, mood)
        })
        .collect())
}

/// Whether a word could be Vietnamese, going by how its syllables are built.
fn is_vietnamese(word: &str) -> bool {
    static SYLLABLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new("^(b|c|ch|d|đ|g|gh|gi|h|k|kh|l|m|n|ng|ngh|nh|p|ph|qu|r|s|t|th|tr|v|x)?[aăâeêioôơuưy]{1,3}(c|ch|m|n|ng|nh|p|t)?$").unwrap()
    });
    let mut tone = false;
    // Take the tone marks off, but keep the letters â, ă, ê, ô, ơ and ư.
    let word = word.to_lowercase();
    let plain = word.nfd().filter(|c| {
        let is_tone = "\u{300}\u{301}\u{303}\u{309}\u{323}".contains(*c);
        tone |= is_tone;
        !is_tone
    });
    let plain: String = plain.collect::<String>().nfc().collect();
    // Syllables that end in c, ch, p or t always have a tone mark.
    SYLLABLE.is_match(&plain) && (tone || !plain.ends_with(['c', 'h', 'p', 't']) || plain.ends_with("nh"))
}

/// The English that is still in a translation, such as THE TYPE. Names are among it.
fn left_over(english: &str, vietnamese: &str, known: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}[\p{L}'’]*").unwrap());
    let plain = |word: &str| word.to_lowercase().replace('’', "'").trim_end_matches('\'').to_string();
    let words = |text: &str| -> Vec<String> { WORD.find_iter(text).map(|w| plain(w.as_str())).collect() };
    let (source, known) = (words(english), words(known));
    let new: Vec<_> = WORD.find_iter(vietnamese).map(|w| (plain(w.as_str()), w.range())).collect();
    let same = |word: &str| word.chars().count() > 1 && source.iter().any(|s| s == word) && !known.iter().any(|k| k == word);
    let mut found: Vec<String> = vec![];
    let mut k = 0;
    while k < new.len() {
        // Neighbors belong together: "the" alone could be Vietnamese, but not next to "type".
        let mut end = k;
        while end < new.len()
            && same(&new[end].0)
            && (end == k || vietnamese[new[end - 1].1.end..new[end].1.start].trim().is_empty())
        {
            end += 1;
        }
        if end > k && (new[k..end].iter().any(|w| !is_vietnamese(&w.0)) || (end - k) * 2 > new.len()) {
            let text = vietnamese[new[k].1.start..new[end - 1].1.end].to_string();
            if !found.contains(&text) {
                found.push(text);
            }
        }
        k = end.max(k + 1);
    }
    found
}

#[derive(Deserialize)]
struct Second {
    words: Vec<Word>,
}
#[derive(Deserialize)]
struct Word {
    kind: String,
    vietnamese: String,
}

/// Has the English words that were left in the lines translated.
fn no_english(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], said: &mut [(String, String)], stop: &AtomicBool,
) -> Result<()> {
    // Words that the user keeps are fine.
    let known = learned.iter().map(|e| e.vietnamese.as_str()).chain([settings.notes.as_str()]).collect::<Vec<_>>().join(" ");
    let mut left: Vec<(String, usize)> = vec![];
    for (i, (block, line)) in blocks.iter().zip(said.iter()).enumerate() {
        for text in left_over(&block.text, &line.0, &known) {
            if !left.iter().any(|l| l.0 == text) {
                left.push((text, i));
            }
        }
    }
    if left.is_empty() {
        return Ok(());
    }
    // Shown the whole line, small models copy it with the English still in it. A blank they do fill.
    let mut question = String::from(
        "Some words in a Vietnamese comic were left in English. For each one write meaning (explain it in five or \
         more other English words, like a dictionary), kind (name: a person or place is called that; sound: a \
         noise, often alone in its line; word: everything else, also in a title), then vietnamese: only the \
         Vietnamese words that go in the blank ___, so that the line reads naturally. Spell sounds the Vietnamese \
         way. Keep names as they are.\n",
    );
    for (n, (text, i)) in left.iter().enumerate() {
        let line = said[*i].0.replace(text.as_str(), "___");
        // Without this, a lone "quack" became a bad doctor.
        let alone = if line.chars().any(char::is_alphabetic) { "" } else { " (all that is heard: an animal, a noise or a cry)" };
        question += &format!("\n{}. {}{alone}\nEnglish line: {}\nVietnamese line: {line}\n", n + 1, text.to_lowercase(), blocks[*i].text);
    }
    let (count, text) = (left.len(), json!({"type": "string"}));
    let format = json!({
        "type": "object", "required": ["words"],
        "properties": {"words": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {
                "type": "object", "required": ["meaning", "kind", "vietnamese"],
                "properties": {
                    "meaning": text, "kind": {"type": "string", "enum": ["name", "sound", "word"]}, "vietnamese": text}}}}});
    let answer: Second = serde_json::from_str(&chat(settings, question, format, 0.0, stop, |_| true)?)?;
    for ((text, _), word) in left.iter().zip(answer.words) {
        for (block, line) in blocks.iter().zip(said.iter_mut()) {
            if let Some(new) = fill(&block.text, &line.0, text, &word) {
                line.0 = new;
            }
        }
    }
    Ok(())
}

/// The line with its English `text` replaced, if the new words are usable.
fn fill(english: &str, line: &str, text: &str, word: &Word) -> Option<String> {
    // Names have a capital letter; in lines of only capitals the model has to know.
    let small = english.contains(&text.to_lowercase());
    let new = word.vietnamese.trim().trim_matches(['.', '!', '?', '"', '_']).trim().to_uppercase();
    let long = new.chars().count() > text.chars().count() * 3 + 12;
    if (word.kind == "name" && !small) || new.is_empty() || long || !left_over(english, &new, "").is_empty() {
        return None;
    }
    let whole = Regex::new(&format!(r"(^|[^\p{{L}}]){}($|[^\p{{L}}])", regex::escape(text))).ok()?;
    let filled = whole.replace_all(line, |c: &regex::Captures| format!("{}{new}{}", &c[1], &c[2])).into_owned();
    (filled != line).then_some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moods_follow_the_shape_and_size() {
        assert_eq!(check_mood("narration", "A", "bubble", false), "speech");
        assert_eq!(check_mood("speech", "A", "box", false), "narration");
        assert_eq!(check_mood("speech", "A!", "bubble", true), "shout");
        assert_eq!(check_mood("nervous", "A!", "art", false), "nervous");
    }

    #[test]
    fn answers_are_cleaned_and_checked() {
        let block = Block { line_height: 0.02, ..Block::default() };
        let line = r#"{"speaker":"a","meaning":"b","vietnamese":"1. [box] xin chào nhé","mood":"happy"}"#;
        let page = |n: usize| format!("{{\"translations\":[{}]}}", vec![line; n].join(","));
        assert_eq!(finish(&page(1), &[&block]).unwrap(), [("XIN CHÀO NHÉ".into(), "happy".into())]);
        assert_eq!(finish(&page(5), &[&block; 5]).unwrap()[0].1, "speech");
        assert!(finish(&page(2), &[&block]).is_err());
        assert!(finish("{\"transl", &[&block]).is_err());
    }

    #[test]
    fn leftover_english_is_found() {
        assert_eq!(left_over("The Potion Contest!", "CUỘC THI POTION!", ""), ["POTION"]);
        assert_eq!(left_over("Not the type to wear hats", "KHÔNG PHẢI THE TYPE ĐỘI MŨ", ""), ["THE TYPE"]);
        assert_eq!(left_over("Look out!", "LOOK OUT!", ""), ["LOOK OUT"]);
        assert_eq!(left_over("I see Komona", "TỚ THẤY KOMONA", ""), ["KOMONA"]);
        assert!(left_over("I see Komona", "TỚ THẤY KOMONA", "Komona is a town").is_empty());
        assert!(left_over("Can you hang on to me?", "CẬU TO GAN THẾ, ĐỢI TỚ NHÉ", "").is_empty());
        for word in ["nghiêng", "được", "khuya", "quyển", "uống", "giếng", "thích", "anh", "ai", "yêu", "tuyệt", "xoong"] {
            assert!(is_vietnamese(word), "{word}");
        }
        for word in ["hat", "it", "type", "look", "wear", "contest", "quack", "back"] {
            assert!(!is_vietnamese(word), "{word}");
        }
    }

    #[test]
    fn blanks_are_filled_and_names_stay() {
        let word = |kind: &str, new: &str| Word { kind: kind.into(), vietnamese: new.into() };
        let potion = |w: &Word| fill("The Potion Contest!", "CUỘC THI POTION!", "POTION", w);
        assert_eq!(potion(&word("word", "thuốc.")).unwrap(), "CUỘC THI THUỐC!");
        assert_eq!(potion(&word("name", "thuốc")), None);
        assert_eq!(potion(&word("word", "POTION")), None);
        assert_eq!(potion(&word("word", "")), None);
        // Small letters can't be a name.
        assert_eq!(fill("our guild is", "GUILD CỦA TỚ", "GUILD", &word("name", "hội")).unwrap(), "HỘI CỦA TỚ");
        // Only whole words.
        assert_eq!(fill("Pot", "POTION", "POT", &word("word", "nồi")), None);
    }

    /// Needs Ollama: cargo test --lib heretic -- --ignored --nocapture
    #[test]
    #[ignore]
    fn heretic_fills_blanks() {
        let lines = [
            ("...and why can I see Komona through the window?", "...VÀ TẠI SAO TỚ LẠI THẤY KOMONA QUA CỬA SỔ?"),
            ("The Potion Contest!", "CUỘC THI POTION!"),
            ("NOT REALLY THE TYPE TO WEAR HATS.", "KHÔNG PHẢI THE TYPE ĐỘI MŨ."),
            ("quacK?", "QUACK?"),
            ("LOOK OUT!", "LOOK OUT!"),
            ("CRASH!", "CRASH!"),
            ("Wait!", "WAIT!"),
            ("Woof woof!", "WOOF WOOF!"),
            ("The guild master sent us to Rivertown.", "CHỦ GUILD GỬI BỌN TỚ ĐẾN RIVERTOWN."),
        ];
        let blocks = lines.map(|l| Block { text: l.0.into(), ..Block::default() });
        let mut said = lines.map(|l| (l.1.to_string(), "speech".to_string()));
        let all: Vec<&Block> = blocks.iter().collect();
        no_english(&Settings::default(), &all, &[], &mut said, &AtomicBool::new(false)).unwrap();
        for line in &said {
            println!("{}", line.0);
        }
        assert!(said[0].0.contains("KOMONA") && said[8].0.contains("RIVERTOWN"));
        assert!(!said[1].0.contains("POTION") && !said[2].0.contains("TYPE") && !said[4].0.contains("LOOK"));
    }

    #[test]
    fn a_stuck_model_is_noticed() {
        let blocks = ["Because here is MY potion!", "Make them jealous of you!", "Make them jealous of you!"]
            .map(|t| Block { text: t.into(), ..Block::default() });
        let all: Vec<&Block> = blocks.iter().collect();
        let answer = |lines: &[&str]| lines.iter().map(|l| format!("{{\"vietnamese\": \"{l}\",\"mood\":\"happy\"}},")).collect::<String>();
        assert!(!stuck("", &all));
        assert!(!stuck(&answer(&["Vì đây là thần dược của tôi!", "Cho họ ghen tị với bạn đi!", "Cho họ ghen tị với bạn đi!"]), &all));
        assert!(stuck(&answer(&["Vì đây là thần dược của tôi!", "Vì đây là thần dược của tôi!"]), &all));
        assert!(!stuck(&answer(&["Không!", "Không!"]), &all));
        assert!(stuck(&format!("{{\"vietnamese\": \"{}", "dài quá ".repeat(20)), &all));
    }

    #[test]
    fn notes_come_after_learned_lines() {
        let block = Block { text: "Hi".into(), ..Block::default() };
        let edit = Edit {
            folder: "f".into(), page: "p".into(), english: "Hello".into(), vietnamese: "CHÀO".into(),
            mood: Some("shout".into()), draft: None, taught: false,
        };
        let text = prompt(&[&block], &[edit], "gangsters");
        assert!(text.find("- Hello -> CHÀO [shout]").unwrap() < text.find("gangsters").unwrap());
        assert!(text.ends_with("\n\n1. Hi"));
    }

    #[test]
    fn address_can_be_short() {
        let s = Settings { address: "192.168.1.5:11434/".into(), ..Settings::default() };
        assert_eq!(s.url("/api/tags"), "http://192.168.1.5:11434/api/tags");
    }
}
