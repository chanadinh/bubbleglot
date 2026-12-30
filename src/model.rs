//! Asks the Ollama model for the Vietnamese.
use crate::{learn::Edit, page::Block};
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { address: "http://127.0.0.1:11434".into(), model: "heretic".into(), notes: String::new(), left_to_right: false, outside: true, flux: false }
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
    let body = json!({
        "model": settings.model, "stream": true, "think": false,
        "messages": [{"role": "user", "content": prompt(blocks, learned, &settings.notes)}],
        "options": {"temperature": 0.3, "num_ctx": 8192},
        "format": {
            "type": "object", "required": ["translations"],
            "properties": {"translations": {
                "type": "array", "minItems": count, "maxItems": count,
                "items": {
                    "type": "object", "required": ["speaker", "meaning", "vietnamese", "mood"],
                    "properties": {"speaker": text, "meaning": text, "vietnamese": text,
                                   "mood": {"type": "string", "enum": MOODS}}}}}},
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
        progress(answer.matches("\"mood\"").count());
    }
    finish(&answer, blocks)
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
