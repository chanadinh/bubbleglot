//! Asks the Ollama model for the translation.
use crate::{
    language::{self, Language},
    learn::Edit,
    page::Block,
    sounds, story,
};
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// What the answer calls the translation. Ollama sorts the parts of an answer by name, so this has to
/// come after "line", "meaning" and "speaker": a model that translates first does it badly.
const KEY: &str = "translation";

pub const MOODS: [&str; 9] =
    ["speech", "narration", "thought", "shout", "angry", "whisper", "nervous", "happy", "scary"];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub address: String,
    pub model: String,
    /// Who is talking, and how they should sound.
    pub notes: String,
    /// The code of the language to translate into. Empty until it is chosen.
    pub language: String,
    /// The notes for the languages that are not chosen now.
    pub other_notes: HashMap<String, String>,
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
        Settings { address: "http://127.0.0.1:11434".into(), model: "heretic".into(), notes: String::new(), language: String::new(), other_notes: HashMap::new(), left_to_right: false, outside: true, flux: false, updates: true }
    }
}

impl Settings {
    fn file() -> std::path::PathBuf {
        crate::data_dir().join("settings.json")
    }
    pub fn load() -> Settings {
        let saved = std::fs::read(Settings::file()).ok().and_then(|b| serde_json::from_slice::<Settings>(&b).ok());
        saved.map_or_else(Settings::default, |mut s| {
            if s.language.is_empty() {
                s.language = "vi".into(); // saved before there was a choice
            }
            s
        })
    }
    pub fn language(&self) -> &'static Language {
        language::find(&self.language)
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

/// What is known about the story so far.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// Names on this page.
    pub names: Vec<String>,
    /// Who says what to whom, one pair in each.
    pub people: Vec<String>,
    /// How the page before ended.
    pub before: Vec<Line>,
}

/// A line of an earlier page.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub english: String,
    pub new: String,
    pub speaker: String,
}

/// A translated line.
#[derive(Clone, Debug, Default)]
pub struct Said {
    pub new: String,
    pub mood: String,
    pub speaker: Option<String>,
}

/// Asks for the names in these lines. In comics everything is in capitals, so names do not stand out,
/// and a small model takes one for a word and translates it.
pub fn find_names(settings: &Settings, lines: &[&str], stop: &AtomicBool) -> Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Names {
        names: Vec<String>,
    }
    if lines.is_empty() {
        return Ok(vec![]);
    }
    let question = format!(
        "List the names in these lines from one page of a comic: names of people, animals, places, schools, hospitals \
         and companies. No ordinary words, no titles such as doctor, no exclamations. The list can be empty.\n\n{}",
        lines.join("\n")
    );
    let format = json!({
        "type": "object", "required": ["names"],
        "properties": {"names": {"type": "array", "maxItems": 10, "items": {"type": "string"}}}});
    let answer = chat(settings, question, format, 0.0, stop, |answer| answer.chars().count() < 600)?;
    Ok(serde_json::from_str::<Names>(&answer)?.names)
}

fn prompt(blocks: &[&Block], learned: &[Edit], known: &Known, notes: &str, language: &Language) -> String {
    let Language { name, advice, usual, .. } = language;
    let calm = |text: &str| story::calm(text, &known.names);
    // Short instructions work best: with more rules and examples, small models
    // copied the examples into the page.
    let mut out = format!(
        "You translate comics into {name}. The lines are one page, in reading order.\n\
         Write the {name} that people really say out loud, not word for word. Keep exactly \
         what each line says. {advice} Keep it short; keep ... ! ?\n",
    );
    if !learned.is_empty() {
        out += "Earlier lines, corrected by the reader. Follow their tone, pronouns and word \
                choices, but translate only the page below:\n";
        for e in learned {
            let mood = match e.mood.as_deref() {
                None | Some("speech" | "narration") => String::new(),
                Some(mood) => format!(" [{mood}]"),
            };
            out += &format!("- {} -> {}{mood}\n", calm(&e.english), calm(&e.translation));
        }
    }
    // After the examples, so that these notes win where the two disagree.
    let notes = if notes.trim().is_empty() { usual } else { notes.trim() };
    out += &format!(
        "Keep the names of people and places as they are in English, unless the notes say \
         otherwise. Notes on who is talking and how: {notes}\n"
    );
    if !known.names.is_empty() {
        out += &format!("Names on this page, to keep as they are: {}.\n", known.names.join(", "));
    }
    if !known.before.is_empty() {
        out += "The page before ended like this. Do not translate it again; the same people keep the same pronouns:\n";
        for line in &known.before {
            let who = if line.speaker.is_empty() { String::new() } else { format!(" ({})", line.speaker) };
            out += &format!("- {} -> {}{who}\n", calm(&line.english), calm(&line.new));
        }
    }
    // Last, so that it wins over the page before.
    if !known.people.is_empty() {
        out += &format!("In this story, always, as I/you:\n- {}\n", known.people.join("\n- "));
    }
    // Naming the speaker and the meaning first gives clearly better translations.
    out += &format!(
        "For each line first write speaker (who talks to whom, and the pronouns they use in \
            {name}; or only the word sound, when the line is a noise such as CRASH or KNOCK that nobody \
            says), then meaning (what the line really says, in plain English, with idioms \
            explained), then {KEY} (the line in {name}), then mood (speech, unless the voice clearly \
         changes). Start each with its line number.\n\n"
    );
    let lines: Vec<String> = blocks.iter().enumerate().map(|(i, b)| {
            // Without this, a small model takes SCRUB for something that is said.
            let kind = if b.loose { "[not in a bubble: a sound or a sign] " } else { "" };
            format!("{}. {kind}{}", i + 1, calm(&b.text))
        })
        .collect();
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
    settings: &Settings, blocks: &[&Block], learned: &[Edit], known: &Known, stop: &AtomicBool, mut progress: impl FnMut(usize),
) -> Result<Vec<Said>> {
    // Known sounds need no model, unless the reader once wrote another one.
    let sound = |b: &Block| {
        if own_line(learned, b) { None } else { sounds::find(&b.text, b.loose, settings.language()) }
    };
    let sounds: Vec<Option<String>> = blocks.iter().map(|b| sound(b)).collect();
    let lines: Vec<&Block> = blocks.iter().zip(&sounds).filter(|(_, s)| s.is_none()).map(|(b, _)| *b).collect();
    let first = blocks.len() - lines.len();
    let mut said = if lines.is_empty() {
        vec![]
    } else {
        translate_lines(settings, &lines, learned, known, stop, |n| progress(first + n))?
    }
    .into_iter();
    let usual = usual_height(blocks);
    let sound = |b: &Block, new| Said { new, mood: if is_loud(b, usual) { "shout" } else { "speech" }.into(), speaker: None };
    Ok((blocks.iter().zip(sounds)).map(|(b, s)| s.map_or_else(|| said.next().unwrap(), |s| sound(b, s))).collect())
}

/// The reader once wrote their own words for this line.
fn own_line(learned: &[Edit], block: &Block) -> bool {
    learned.iter().any(|e| e.english.trim().eq_ignore_ascii_case(block.text.trim()))
}

/// Whether this can be the translation of a word or two on artwork. A model without an answer writes
/// a remark instead, such as "there is no word for this", and "Ta-" is a misread Japanese sound.
fn fits(english: &str, new: &str) -> bool {
    let words = |t: &str| t.split_whitespace().count();
    let misread = english.chars().filter(|c| c.is_alphabetic()).count() < 3 && english.chars().any(char::is_lowercase);
    !misread && words(new) <= 2 * words(english) + 1
}

fn usual_height(blocks: &[&Block]) -> f64 {
    let mut heights: Vec<f64> = blocks.iter().map(|b| b.line_height).collect();
    heights.sort_by(f64::total_cmp);
    heights[heights.len() / 2]
}
fn is_loud(block: &Block, usual: f64) -> bool {
    block.line_height > usual * 1.35
}

fn translate_lines(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], known: &Known, stop: &AtomicBool, mut progress: impl FnMut(usize),
) -> Result<Vec<Said>> {
    let (count, language) = (blocks.len(), settings.language());
    let text = json!({"type": "string"});
    let format = json!({
        "type": "object", "required": ["translations"],
        "properties": {"translations": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {
                "type": "object", "required": ["line", "speaker", "meaning", KEY, "mood"],
                "properties": {"line": {"type": "integer"}, "speaker": text, "meaning": text, KEY: text,
                               "mood": {"type": "string", "enum": MOODS}}}}}});
    let mut tries = 0;
    let answer = loop {
        // Now and then a model gets stuck and writes one line into every bubble. Then it starts over.
        let mut is_stuck = false;
        let answer = chat(settings, prompt(blocks, learned, known, &settings.notes, language), format.clone(), 0.3, stop, |answer| {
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
    let mut heard = hear(settings, blocks, learned, &answer, &mut said, stop).unwrap_or_default();
    // A drawn sound without a good word for it stays as the artist drew it.
    for (i, block) in blocks.iter().enumerate() {
        if block.loose && !heard.contains(&i) && !own_line(learned, block) && !fits(&block.text, &said[i].0) {
            said[i].0.clear();
            heard.push(i);
        }
    }
    // A sound can be the same in English.
    let words: Vec<usize> = (0..blocks.len()).filter(|i| !heard.contains(i)).collect();
    let (lines, mut rest): (Vec<&Block>, Vec<_>) = words.iter().map(|&i| (blocks[i], said[i].clone())).unzip();
    let result = no_english(settings, &lines, learned, &known.names, &mut rest, stop)
        .and_then(|()| keep_names(settings, &lines, learned, &known.names, &mut rest, stop));
    words.into_iter().zip(rest).for_each(|(i, line)| said[i] = line);
    match result {
        Err(_) if stop.load(Ordering::Relaxed) => bail!("stopped"),
        _ => {
            let mut speakers = speakers(&answer).into_iter();
            let mut next = || speakers.next().filter(|s| !s.is_empty());
            Ok(said.into_iter().map(|(new, mood)| Said { new, mood, speaker: next() }).collect())
        }
    }
}

/// Whether an unfinished answer skips or repeats a line, or has one that is far too long.
fn stuck(answer: &str, blocks: &[&Block]) -> bool {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r#""{KEY}":\s*"((?:[^"\\]|\\.)*)"#)).unwrap());
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""line":\s*(\d+)\s*,"#).unwrap());
    // Out of step, every bubble would get the text of its neighbor.
    if NUMBER.captures_iter(answer).enumerate().any(|(i, c)| c[1].parse() != Ok(i + 1)) {
        return true;
    }
    // The model can also ramble in "meaning", or write blanks without end.
    let entries = answer.matches("\"line\"").count();
    let entry = answer.rsplit("\"line\"").next().unwrap_or("").chars().count();
    if entry > blocks.get(entries.saturating_sub(1)).map_or(0, |b| b.text.chars().count()) * 8 + 600 {
        return true;
    }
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
    translations: Vec<Entry>,
}
#[derive(Deserialize)]
struct Entry {
    translation: String,
    mood: String,
}

fn finish(answer: &str, blocks: &[&Block]) -> Result<Vec<(String, String)>> {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+[.)]\s*|\[[^\]]*\]\s*").unwrap());
    let answer: Answer = serde_json::from_str(answer).map_err(|_| anyhow!("the model gave an unusable answer; try again"))?;
    let mut said: Vec<(String, String)> = (answer.translations.into_iter())
        .map(|s| (MARKS.replace_all(&s.translation, "").trim().to_uppercase(), s.mood))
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
    let usual = usual_height(blocks);
    Ok((said.into_iter().zip(blocks))
        .map(|((new, mood), b)| {
            let mood = check_mood(&mood, &new, b.shape.as_deref().unwrap_or("bubble"), is_loud(b, usual));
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
fn left_over(english: &str, translation: &str, known: &str, language: &Language) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}[\p{L}'’]*").unwrap());
    let plain = |word: &str| word.to_lowercase().replace('’', "'").trim_end_matches('\'').trim_end_matches("'s").to_string();
    let words = |text: &str| -> Vec<String> { WORD.find_iter(text).map(|w| plain(w.as_str())).collect() };
    let (source, known) = (words(english), words(known));
    let new: Vec<_> = WORD.find_iter(translation).map(|w| (plain(w.as_str()), w.range())).collect();
    let same = |word: &str| word.chars().count() > 1 && source.iter().any(|s| s == word) && !known.iter().any(|k| k == word);
    let mut found: Vec<String> = vec![];
    let mut k = 0;
    while k < new.len() {
        // Neighbors belong together: "the" alone could be Vietnamese, but not next to "type".
        let mut end = k;
        while end < new.len()
            && same(&new[end].0)
            && (end == k || translation[new[end - 1].1.end..new[end].1.start].chars().all(|c| " &-\n".contains(c)))
        {
            end += 1;
        }
        let run = &new[k..end];
        let left = if language.code == "vi" {
            run.iter().any(|w| !is_vietnamese(&w.0)) || run.len() * 2 > new.len()
        } else {
            // These languages share words with English. The model tells the shared ones apart;
            // the shortest ones, such as "no", are not worth asking about.
            let longest = run.iter().map(|w| w.0.chars().count()).max().unwrap_or(0);
            longest > 3 || (longest == 3 && run.len() * 2 > new.len())
        };
        if end > k && left {
            let text = translation[new[k].1.start..new[end - 1].1.end].to_string();
            if !found.contains(&text) {
                found.push(text);
            }
        }
        k = end.max(k + 1);
    }
    found
}

/// Names in ordinary sentences: a capital letter in the middle, among small words. In a title such as
/// "The Potion Contest" every word has one, so that says nothing.
fn plain_names(english: &str) -> Vec<String> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}[\p{L}'’]*").unwrap());
    static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^.!?…]+").unwrap());
    let mut found = vec![];
    for part in PART.find_iter(english) {
        let words: Vec<&str> = WORD.find_iter(part.as_str()).map(|w| w.as_str()).collect();
        let small = |w: &&&str| w.chars().count() > 2 && w.chars().all(|c| !c.is_uppercase());
        if words.iter().filter(small).count() < 2 {
            continue;
        }
        for word in words.iter().skip(1) {
            let word = word.trim_end_matches("'s").trim_end_matches("’s");
            let mut letters = word.chars();
            if letters.next().is_some_and(char::is_uppercase) && word.chars().count() > 1 && letters.all(char::is_lowercase) {
                found.push(word.to_string());
            }
        }
    }
    found
}

#[derive(Deserialize)]
struct Second {
    words: Vec<Word>,
}
#[derive(Deserialize)]
struct Word {
    #[serde(default)]
    kind: String,
    translation: String,
}

/// Who says each line of an answer to whom.
fn speakers(answer: &str) -> Vec<String> {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    let lines = answer["translations"].as_array().into_iter().flatten();
    lines.map(|l| l["speaker"].as_str().unwrap_or("").trim().to_string()).collect()
}

/// Has lines written again in which a name got lost, because the model took it for a word.
fn keep_names(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], names: &[String], said: &mut [(String, String)], stop: &AtomicBool,
) -> Result<()> {
    // The reader may have their own word for a name.
    let own = |name: &str| story::has(&settings.notes, name) || learned.iter().any(|e| story::has(&e.english, name) && !story::has(&e.translation, name));
    let mut lost: Vec<(usize, &String)> = vec![];
    for (i, (block, line)) in blocks.iter().zip(said.iter()).enumerate() {
        lost.extend(names.iter().filter(|n| story::has(&block.text, n) && !story::has(&line.0, n) && !own(n)).map(|n| (i, n)));
    }
    if lost.is_empty() {
        return Ok(());
    }
    let name = settings.language().name;
    let mut question = format!(
        "In these {name} comic lines a name was translated by mistake or left out. Write each line again in {name}, \
         with the name exactly as given, and change nothing else.\n"
    );
    for (n, (i, lost)) in lost.iter().enumerate() {
        question += &format!("\n{}. Name: {lost}\nEnglish line: {}\n{name} line: {}\n", n + 1, story::calm(&blocks[*i].text, names), story::calm(&said[*i].0, names));
    }
    let count = lost.len();
    let format = json!({
        "type": "object", "required": ["lines"],
        "properties": {"lines": {"type": "array", "minItems": count, "maxItems": count, "items": {"type": "string"}}}});
    let answer = chat(settings, question, format, 0.0, stop, |answer| answer.chars().count() < 400 * count + 400)?;
    #[cfg(test)]
    println!("{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
    for ((i, name), new) in lost.into_iter().zip(answer["lines"].as_array().into_iter().flatten()) {
        let new = new.as_str().unwrap_or("").trim().to_uppercase();
        if story::has(&new, name) && new.chars().count() < said[i].0.chars().count() * 2 + 20 {
            said[i].0 = new;
        }
    }
    Ok(())
}

/// Asks about possible sounds once more, on their own: among the lines of a page, a small model
/// makes a sentence out of them. Returns which lines were sounds.
fn hear(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], answer: &str, said: &mut [(String, String)], stop: &AtomicBool,
) -> Result<Vec<usize>> {
    let speakers = speakers(answer);
    let name = settings.language().name;
    let short = |b: &Block| b.text.split_whitespace().count() < 4 && b.text.chars().any(char::is_alphabetic);
    let is_sound = |s: &String| s.to_lowercase().starts_with("sound");
    let maybe: Vec<usize> = (0..blocks.len())
        .filter(|&i| short(blocks[i]) && !own_line(learned, blocks[i]) && (blocks[i].loose || speakers.get(i).is_some_and(is_sound)))
        .collect();
    if maybe.is_empty() {
        return Ok(vec![]);
    }
    let mut heard = vec![];
    let mut question = format!(
        "These words are drawn into the pictures of a comic. Many are noises. For each one write kind (noise: \
         a sound effect; sign: something written on a door, wall or paper; speech: something a person says), \
         then meaning (for a noise: what makes it and what it sounds like), then {KEY} in {name}. For a noise, \
         write the short sound word that {name} comics use for it, one or two words that imitate the noise, \
         never a sentence or a description. No English may be left.\n"
    );
    for (n, &i) in maybe.iter().enumerate() {
        question += &format!("\n{}. {}", n + 1, blocks[i].text.to_lowercase());
    }
    let (count, text) = (maybe.len(), json!({"type": "string"}));
    let format = json!({
        "type": "object", "required": ["words"],
        "properties": {"words": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {
                "type": "object", "required": ["kind", "meaning", KEY],
                "properties": {"kind": {"type": "string", "enum": ["noise", "sign", "speech"]}, "meaning": text, KEY: text}}}}});
    let answer = chat(settings, question, format, 0.0, stop, |answer| answer.chars().count() < 500 * count + 500)?;
    #[cfg(test)]
    println!("{answer}");
    let answer: Second = serde_json::from_str(&answer)?;
    for (i, word) in maybe.into_iter().zip(answer.words) {
        // "RÔ-RÔ" can be on two lines.
        let new = word.translation.replace('-', " ").trim().to_uppercase();
        // What somebody says, or a sign, was translated better together with the page.
        if word.kind == "noise" && !new.is_empty() && new.split_whitespace().count() < 4 && fits(&blocks[i].text, &new) {
            let mood = if is_loud(blocks[i], usual_height(blocks)) { "shout" } else { "speech" };
            said[i] = (new, mood.into());
            heard.push(i);
        }
    }
    Ok(heard)
}

/// Has the English words that were left in the lines translated.
fn no_english(
    settings: &Settings, blocks: &[&Block], learned: &[Edit], names: &[String], said: &mut [(String, String)], stop: &AtomicBool,
) -> Result<()> {
    let language = settings.language();
    let name = language.name;
    // Words that the user keeps are fine.
    let known = learned.iter().map(|e| e.translation.as_str()).chain([settings.notes.as_str()]).collect::<Vec<_>>().join(" ");
    let known = blocks.iter().flat_map(|b| plain_names(&b.text)).chain(names.iter().cloned()).fold(known, |all, name| all + " " + &name);
    let mut left: Vec<(String, usize)> = vec![];
    for (i, (block, line)) in blocks.iter().zip(said.iter()).enumerate() {
        for text in left_over(&block.text, &line.0, &known, language) {
            if !left.iter().any(|l| l.0 == text) {
                left.push((text, i));
            }
        }
    }
    if left.is_empty() {
        return Ok(());
    }
    // Shown the whole line, small models copy it with the English still in it. A blank they do fill.
    let mut question = format!(
        "Some words in {} {name} comic were left in English. For each one write meaning (explain it in five or \
         more other English words, like a dictionary), kind (name: a person or place is called that; sound: a \
         noise, often alone in its line; word: everything else, also in a title), then {KEY}: only the \
         {name} words that go in the blank ___, so that the line reads naturally. Spell sounds the {name} \
         way. Keep names as they are.\n",
        if name.starts_with('I') { "an" } else { "a" },
    );
    for (n, (text, i)) in left.iter().enumerate() {
        let line = said[*i].0.replace(text.as_str(), "___");
        // Without this, a lone "quack" became a bad doctor.
        let alone = match line.chars().any(char::is_alphabetic) {
            true => "",
            false if text.contains(' ') => " (this is the whole line)",
            false => " (all that is heard: an animal, a noise or a cry)",
        };
        question += &format!("\n{}. {}{alone}\nEnglish line: {}\n{name} line: {line}\n", n + 1, text.to_lowercase(), blocks[*i].text);
    }
    let (count, text_type) = (left.len(), json!({"type": "string"}));
    let format = json!({
        "type": "object", "required": ["words"],
        "properties": {"words": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {
                "type": "object", "required": ["meaning", "kind", KEY],
                "properties": {
                    "meaning": text_type, "kind": {"type": "string", "enum": ["name", "sound", "word"]}, KEY: text_type}}}}});
    let answer = chat(settings, question, format, 0.0, stop, |answer| answer.chars().count() < 500 * count + 500)?;
    #[cfg(test)]
    println!("{answer}");
    // Without a usable answer the lines stay as they are: a few English words are better than no page.
    let Ok(answer) = serde_json::from_str::<Second>(&answer) else { return Ok(()) };
    let mut put = |text: &str, kind: &str, new: &str| {
        let mut used = false;
        for (block, line) in blocks.iter().zip(said.iter_mut()) {
            if let Some(filled) = fill(&block.text, &line.0, text, kind, new, language) {
                (line.0, used) = (filled, true);
            }
        }
        used
    };
    let mut again: Vec<&str> = vec![];
    for ((text, _), word) in left.iter().zip(&answer.words) {
        if !put(text, &word.kind, &word.translation) && word.kind != "name" {
            again.push(text);
        }
    }
    if again.is_empty() {
        return Ok(());
    }
    // Some words come back in English even with their meaning. Asked as in a dictionary, most do not.
    let mut question = format!(
        "Write each of these English words in {name}, as in a dictionary. No English may be left; if {name} has \
         no word for it, spell it the {name} way.\n"
    );
    for (n, text) in again.iter().enumerate() {
        question += &format!("\n{}. {}", n + 1, text.to_lowercase().replace('&', "and"));
    }
    let count = again.len();
    let format = json!({
        "type": "object", "required": ["words"],
        "properties": {"words": {
            "type": "array", "minItems": count, "maxItems": count,
            "items": {"type": "object", "required": ["english", KEY], "properties": {"english": text_type, KEY: text_type}}}}});
    let answer = chat(settings, question, format, 0.0, stop, |answer| answer.chars().count() < 500 * count + 500)?;
    #[cfg(test)]
    println!("{answer}");
    let Ok(answer) = serde_json::from_str::<Second>(&answer) else { return Ok(()) };
    for (text, word) in again.iter().zip(&answer.words) {
        put(text, "word", &word.translation);
    }
    Ok(())
}

/// The line with its English `text` replaced, if the new words are usable.
fn fill(english: &str, line: &str, text: &str, kind: &str, new: &str, language: &Language) -> Option<String> {
    // Names have a capital letter; in lines of only capitals the model has to know.
    let small = english.contains(&text.to_lowercase());
    let new = new.trim().trim_matches(['.', '!', '?', '¡', '¿', '"', '_']).trim().to_uppercase();
    let long = new.chars().count() > text.chars().count() * 3 + 12;
    if (kind == "name" && !small) || new.is_empty() || long || !left_over(english, &new, "", language).is_empty() {
        return None;
    }
    let whole = Regex::new(&format!(r"(^|[^\p{{L}}]){}($|[^\p{{L}}])", regex::escape(text))).ok()?;
    let filled = whole.replace_all(line, |c: &regex::Captures| format!("{}{new}{}", &c[1], &c[2])).into_owned();
    (filled != line).then_some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vi() -> &'static Language {
        language::find("vi")
    }

    #[test]
    fn remarks_and_misread_sounds_are_not_drawn() {
        assert!(fits("ROLF", "RÔ RÔ") && fits("EMERGENCY ENTRANCE", "CỬA VÀO KHẨN CẤP") && fits("NO!", "KHÔNG!"));
        assert!(!fits("ROLE ROLF", "KHÔNG CÓ TỪ TIẾNG VIỆT TƯƠNG ỨNG!"));
        assert!(!fits("Ta-", "TÁCH"));
    }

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
        let line = r#"{"speaker":"a","meaning":"b","translation":"1. [box] xin chào nhé","mood":"happy"}"#;
        let page = |n: usize| format!("{{\"translations\":[{}]}}", vec![line; n].join(","));
        assert_eq!(finish(&page(1), &[&block]).unwrap(), [("XIN CHÀO NHÉ".into(), "happy".into())]);
        assert_eq!(finish(&page(5), &[&block; 5]).unwrap()[0].1, "speech");
        assert!(finish(&page(2), &[&block]).is_err());
        assert!(finish("{\"transl", &[&block]).is_err());
    }

    #[test]
    fn leftover_english_is_found() {
        assert_eq!(left_over("The Potion Contest!", "CUỘC THI POTION!", "", vi()), ["POTION"]);
        assert_eq!(left_over("Not the type to wear hats", "KHÔNG PHẢI THE TYPE ĐỘI MŨ", "", vi()), ["THE TYPE"]);
        assert_eq!(left_over("Look out!", "LOOK OUT!", "", vi()), ["LOOK OUT"]);
        assert_eq!(left_over("I see Komona", "TỚ THẤY KOMONA", "", vi()), ["KOMONA"]);
        assert!(left_over("I see Komona", "TỚ THẤY KOMONA", "Komona is a town", vi()).is_empty());
        assert!(left_over("Can you hang on to me?", "CẬU TO GAN THẾ, ĐỢI TỚ NHÉ", "", vi()).is_empty());
        for word in ["nghiêng", "được", "khuya", "quyển", "uống", "giếng", "thích", "anh", "ai", "yêu", "tuyệt", "xoong"] {
            assert!(is_vietnamese(word), "{word}");
        }
        for word in ["hat", "it", "type", "look", "wear", "contest", "quack", "back"] {
            assert!(!is_vietnamese(word), "{word}");
        }
    }

    #[test]
    fn blanks_are_filled_and_names_stay() {
        let word = |kind, new| (kind, new);
        let potion = |w: &(&str, &str)| fill("The Potion Contest!", "CUỘC THI POTION!", "POTION", w.0, w.1, vi());
        assert_eq!(potion(&word("word", "thuốc.")).unwrap(), "CUỘC THI THUỐC!");
        assert_eq!(potion(&word("name", "thuốc")), None);
        assert_eq!(potion(&word("word", "POTION")), None);
        assert_eq!(potion(&word("word", "")), None);
        // Small letters can't be a name.
        assert_eq!(fill("our guild is", "GUILD CỦA TỚ", "GUILD", "name", "hội", vi()).unwrap(), "HỘI CỦA TỚ");
        // Only whole words.
        assert_eq!(fill("Pot", "POTION", "POT", "word", "nồi", vi()), None);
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
        no_english(&Settings::default(), &all, &[], &[], &mut said, &AtomicBool::new(false)).unwrap();
        for line in &said {
            println!("{}", line.0);
        }
        assert!(said[0].0.contains("KOMONA") && said[8].0.contains("RIVERTOWN"));
        assert!(!said[1].0.contains("POTION") && !said[2].0.contains("TYPE") && !said[4].0.contains("LOOK"));
    }

    #[test]
    #[ignore]
    fn heretic_hears_sounds() {
        // Real lines; the marked ones have no bubble.
        let pages: [&[(&str, bool)]; 3] = [
            &[
                ("SCRUB", true), ("I'VE BEEN HERE OVER 24 HOURS SINCE YESTERDAY MORNING.", false),
                ("HELPING OUT WITH THE DOCTOR'S EXPERI- MENTS.", false), ("I ONLY SLEPT 3 HOURS...", false),
                ("SCRUB", true), ("THEN I WIN.", false), ("YEAH, ME TOO.", false), ("I ONLY SLEPT 2 HOURS!", false),
            ],
            &[
                ("KNOCK KNOCK", true), ("PLEASED TO MEET YOU!", false), ("ROLF ROLF", true), ("UM I, UH..", false),
                ("SLUUURP", false), ("EAT WHEN YA CAN EAT.", false), ("WEE OOO", true), ("SKREEE", true),
            ],
            &[
                ("Ladies & Gentlemen...", false), ("... Potion of ZOMBIFICATION!", false), ("Clap clap", true),
                ("EMERGENCY ENTRANCE", true), ("Wait!", false), ("No!", false),
            ],
        ];
        let code = std::env::var("TO").unwrap_or("vi".into());
        for lines in pages {
            let blocks: Vec<Block> =
                lines.iter().map(|l| Block { text: l.0.into(), loose: l.1, line_height: 0.02, ..Block::default() }).collect();
            let settings = Settings { language: code.clone(), ..Settings::default() };
            let said = translate(&settings, &blocks.iter().collect::<Vec<_>>(), &[], &Known::default(), &AtomicBool::new(false), |_| ()).unwrap();
            for (l, s) in lines.iter().zip(said) {
                println!("{:40} {} ({})", l.0.chars().take(38).collect::<String>(), s.new, s.mood);
            }
        }
    }

    #[test]
    #[ignore]
    fn heretic_fills_blanks_in_indonesian() {
        let lines = [
            ("... Potion of ZOMBIFICATION!", "MINUMAN RAMUAN ZOMBIFICATION!"),
            ("The contest starts now!", "CONTEST DIMULAI SEKARANG!"),
            ("...from the forest of Squirrel's End, Pepper!", "DARI HUTAN SQUIRREL'S END, PEPPER!"),
        ];
        let blocks = lines.map(|l| Block { text: l.0.into(), ..Block::default() });
        let mut said = lines.map(|l| (l.1.to_string(), "speech".to_string()));
        let all: Vec<&Block> = blocks.iter().collect();
        let settings = Settings { language: "id".into(), ..Settings::default() };
        no_english(&settings, &all, &[], &[], &mut said, &AtomicBool::new(false)).unwrap();
        println!("{said:?}");
        assert!(!said[0].0.contains("ZOMBIFICATION") && !said[1].0.contains("CONTEST") && said[2].0.contains("PEPPER"));
    }

    #[test]
    fn shared_words_are_asked_about_but_short_ones_are_not() {
        let es = language::find("es");
        assert_eq!(left_over("The Potion Contest!", "¡EL CONCURSO DE POTION!", "", es), ["POTION"]);
        assert_eq!(left_over("Ladies & Gentlemen...", "¡LADIES & GENTLEMEN...", "", es), ["LADIES & GENTLEMEN"]);
        assert_eq!(left_over("Run for it!", "¡RUN FOR IT!", "", es), ["RUN FOR IT"]);
        assert!(left_over("From the forest of Squirrel's End!", "DEL BOSQUE DE SQUIRREL'S END", "Squirrel End", es).is_empty());
        assert!(left_over("No, not me!", "¡NO, A MÍ NO!", "", es).is_empty());
        assert_eq!(fill("The Potion Contest!", "¡EL CONCURSO DE POTION!", "POTION", "word", "pociones", es).unwrap(), "¡EL CONCURSO DE POCIONES!");
    }

    #[test]
    fn every_language_has_its_own_words() {
        let block = Block { text: "Hi".into(), ..Block::default() };
        for l in &language::ALL {
            let text = prompt(&[&block], &[], &Known::default(), "", l);
            assert!(text.contains(l.name) && text.contains(l.advice) && text.contains(l.usual));
            assert!(l.code == "vi" || !text.contains("Vietnamese"));
        }
    }

    #[test]
    fn names_are_known_from_ordinary_sentences() {
        assert_eq!(plain_names("...not to forget our local girl, Komona's very own witch Saffron!"), ["Komona", "Saffron"]);
        assert_eq!(plain_names("Our third participant comes from the lands of the setting moons, Shichimi!"), ["Shichimi"]);
        assert!(plain_names("The Potion Contest!").is_empty());
        assert!(plain_names("Because here is MY Potion! And Now What").is_empty());
        assert!(plain_names("LOOK OUT!").is_empty());
    }

    #[test]
    fn a_stuck_model_is_noticed() {
        let blocks = ["Because here is MY potion!", "Make them jealous of you!", "Make them jealous of you!"]
            .map(|t| Block { text: t.into(), ..Block::default() });
        let all: Vec<&Block> = blocks.iter().collect();
        let answer = |lines: &[&str]| lines.iter().map(|l| format!("{{\"translation\": \"{l}\",\"mood\":\"happy\"}},")).collect::<String>();
        assert!(!stuck("", &all));
        assert!(!stuck(r#"[{"line": 1, "meaning": "a"}, {"line": 2, "#, &all));
        assert!(stuck(r#"[{"line": 1, "meaning": "a"}, {"line": 3, "#, &all));
        assert!(!stuck(&answer(&["Vì đây là thần dược của tôi!", "Cho họ ghen tị với bạn đi!", "Cho họ ghen tị với bạn đi!"]), &all));
        assert!(stuck(&answer(&["Vì đây là thần dược của tôi!", "Vì đây là thần dược của tôi!"]), &all));
        assert!(!stuck(&answer(&["Không!", "Không!"]), &all));
        assert!(stuck(&format!("[{{\"line\": 1, \"meaning\": \"{}", "so ".repeat(400)), &all));
        assert!(stuck(&format!("[{{\"line\": 1, {}", " ".repeat(1200)), &all));
        assert!(stuck(&format!("{{\"translation\": \"{}", "dài quá ".repeat(20)), &all));
    }

    #[test]
    fn notes_come_after_learned_lines() {
        let block = Block { text: "Hi".into(), ..Block::default() };
        let edit = Edit {
            folder: "f".into(), page: "p".into(), english: "Hello".into(), translation: "CHÀO".into(),
            language: "vi".into(),
            mood: Some("shout".into()), draft: None, taught: false,
        };
        let text = prompt(&[&block], &[edit], &Known::default(), "gangsters", vi());
        assert!(text.find("- Hello -> Chào [shout]").unwrap() < text.find("gangsters").unwrap());
        assert!(text.ends_with("\n\n1. Hi"));
    }

    #[test]
    fn the_prompt_has_the_story_so_far() {
        let block = Block { text: "COME ON, SAITO!".into(), ..Block::default() };
        let line = Line { english: "WHO ARE YOU?".into(), new: "CẬU LÀ AI?".into(), speaker: "a student to Saito".into() };
        let known = Known { names: vec!["Saito".into()], people: vec!["Saito to the boss: em/anh".into()], before: vec![line] };
        let text = prompt(&[&block], &[], &known, "", vi());
        assert!(text.find("page before") < text.find("always, as I/you"));
        assert!(text.contains("always, as I/you:\n- Saito to the boss: em/anh\n"));
        assert!(text.contains("keep as they are: Saito.") && text.contains("- Who are you? -> Cậu là ai? (a student to Saito)"));
        assert!(!prompt(&[&block], &[], &Known::default(), "", vi()).contains("page before"));
    }

    #[test]
    fn address_can_be_short() {
        let s = Settings { address: "192.168.1.5:11434/".into(), ..Settings::default() };
        assert_eq!(s.url("/api/tags"), "http://192.168.1.5:11434/api/tags");
    }
}
