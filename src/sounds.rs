//! The most common sounds in comics. Small models take SCRUB or KNOCK for something that is said.
use crate::language::Language;

/// The languages of the columns below.
const CODES: [&str; 7] = ["vi", "id", "es", "pt", "fr", "de", "it"];

/// English, with every letter once ("brrring" is "bring"), and the same sound in each language.
/// Those marked true are never a word that somebody says, so they count inside a bubble as well.
#[rustfmt::skip]
const SOUNDS: [(&str, bool, [&str; 7]); 33] = [
    ("badump", true, ["THÌNH THỊCH", "DEG DEG", "BUM BUM", "TUM TUM", "BOUM BOUM", "POCH POCH", "TUTUM"]),
    ("bang", false, ["ĐOÀNG", "DOR", "BANG", "BANG", "PAN", "PENG", "BANG"]),
    ("bep", true, ["BÍP", "BIP", "BIP", "BIP", "BIP", "PIEP", "BIP"]),
    ("bom", true, ["BÙM", "DUAR", "BUM", "BUM", "BOUM", "BUMM", "BUM"]),
    ("bring", true, ["RENG", "KRING", "RING", "TRIM", "DRING", "RRRING", "DRIN"]),
    ("buz", false, ["RÈ", "BZZT", "BZZ", "BZZ", "BZZ", "BRUMM", "BZZ"]),
    ("chomp", true, ["NGOẠM", "KRAUK", "ÑAM", "NHAC", "MIAM", "MAMPF", "GNAM"]),
    ("clap", false, ["BỘP", "PROK", "PLAS", "CLAP", "CLAP", "KLATSCH", "CLAP"]),
    ("clater", true, ["LẠCH CẠCH", "KLONTANG", "CLAC", "CLAC", "CLAC", "KLAPPER", "CLAC"]),
    ("click", true, ["CẠCH", "KLIK", "CLIC", "CLIQUE", "CLIC", "KLICK", "CLIC"]),
    ("crack", false, ["RẮC", "KREK", "CRAC", "CRAC", "CRAC", "KNACKS", "CRAC"]),
    ("crash", false, ["RẦM", "BRAK", "CRASH", "CRASH", "CRASH", "KRACH", "CRASH"]),
    ("creak", true, ["KÉT", "KRIET", "CRIC", "NHEC", "CRIC", "KNARZ", "CRIC"]),
    ("drip", false, ["TÁCH", "TES", "PLIC", "PLIC", "PLIC", "TROPF", "PLIC"]),
    ("gulp", true, ["ỰC", "GLEK", "GLUP", "GLUP", "GLOUPS", "SCHLUCK", "GULP"]),
    ("knock", false, ["CỐC", "TOK", "TOC", "TOC", "TOC", "KLOPF", "TOC"]),
    ("meow", true, ["MEO", "MEONG", "MIAU", "MIAU", "MIAOU", "MIAU", "MIAO"]),
    ("ring", false, ["RENG", "KRING", "RING", "TRIM", "DRING", "RRRING", "DRIN"]),
    ("rustle", true, ["SỘT SOẠT", "SREK", "FRUS", "FRU", "FROU", "RASCHEL", "FRUSC"]),
    ("scrub", false, ["CỌ CỌ", "GOSOK GOSOK", "FROTA FROTA", "ESFREGA", "FROTT FROTT", "SCHRUBB", "SFREGA"]),
    ("slam", false, ["RẦM", "BRAK", "BLAM", "BLAM", "VLAN", "RUMMS", "SBAM"]),
    ("slap", false, ["CHÁT", "PLAK", "PLAF", "PLAFT", "CLAC", "KLATSCH", "SCIAFF"]),
    ("slurp", true, ["SỤP", "SRUUP", "SLURP", "SLURP", "SLURP", "SCHLÜRF", "SLURP"]),
    ("snif", true, ["SỤT SỊT", "HIKS", "SNIF", "SNIF", "SNIF", "SCHNIEF", "SNIFF"]),
    ("sob", true, ["HỨC", "HIKS", "SNIF", "SNIF", "SNIF", "SCHLUCHZ", "SOB"]),
    ("splash", true, ["TÙM", "BYUR", "CHOF", "TCHIBUM", "PLOUF", "PLATSCH", "SPLASH"]),
    ("tap", false, ["CỘP", "TAP", "TAP", "TAP", "TAP", "TAPP", "TAP"]),
    ("thud", true, ["BỊCH", "BUK", "PUM", "TUM", "BOUM", "PLUMPS", "TONF"]),
    ("thump", true, ["THỊCH", "DEG", "PUM", "TUM", "BOUM", "POCH", "TUM"]),
    ("whosh", true, ["VÚT", "WUSH", "FIU", "VUSH", "VOUCH", "WUSCH", "WOOSH"]),
    ("whack", true, ["BỐP", "BUK", "ZAS", "PAF", "PAF", "ZACK", "PAF"]),
    ("wof", true, ["GÂU", "GUK", "GUAU", "AU", "OUAF", "WUFF", "BAU"]),
    ("zap", true, ["XẸT", "ZAP", "ZAS", "ZAP", "ZAP", "ZAPP", "ZAP"]),
];

/// The sound of this line in another language, if the line is nothing but one known sound.
/// `loose`: it has no bubble.
pub fn find(text: &str, loose: bool, language: &Language) -> Option<String> {
    let mut words: Vec<String> = vec![];
    for word in text.to_lowercase().split(|c: char| !c.is_alphabetic() && c != '-').filter(|w| !w.is_empty()) {
        let mut plain: Vec<char> = word.chars().filter(|c| *c != '-').collect();
        plain.dedup();
        words.push(plain.into_iter().collect());
    }
    let first = words.first()?;
    if words.len() > 4 || words.iter().any(|w| w != first) {
        return None;
    }
    let (_, always, all) = SOUNDS.iter().find(|s| s.0 == first)?;
    // "Bang." in a bubble can be talk, but not "Bang bang".
    if !loose && !always && words.len() == 1 {
        return None;
    }
    let sound = all[CODES.iter().position(|c| *c == language.code)?];
    let times = if sound.contains(' ') { 1 } else { words.len() };
    let end = if text.trim_end().ends_with('!') { "!" } else { "" };
    let start = if language.code == "es" && !end.is_empty() { "¡" } else { "" };
    Some(format!("{start}{}{end}", vec![sound; times].join(" ")))
}

/// Whether a word is the known one with at most one letter wrong, missing or too many, such as KTOCK.
pub fn near(word: &str, known: &str) -> bool {
    let (word, known): (Vec<char>, Vec<char>) = (word.to_lowercase().chars().collect(), known.to_lowercase().chars().collect());
    let start = word.iter().zip(&known).take_while(|(a, b)| a == b).count();
    let end = word.iter().rev().zip(known.iter().rev()).take_while(|(a, b)| a == b).count();
    // Short words are too much alike.
    word == known || known.len() > 3 && word.len().abs_diff(known.len()) < 2 && start + end + 1 >= word.len().max(known.len())
}

/// The known sound in a word that was maybe read wrongly.
pub fn nearest(word: &str) -> Option<&'static str> {
    let exact = SOUNDS.iter().find(|s| s.0.eq_ignore_ascii_case(word));
    exact.or_else(|| SOUNDS.iter().find(|s| near(word, s.0))).map(|s| s.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::language;

    #[test]
    fn known_sounds_are_found_however_they_are_drawn() {
        let find = |text: &str, loose, code| super::find(text, loose, language::find(code));
        assert_eq!(find("KNOCK KNOCK", false, "vi").unwrap(), "CỐC CỐC");
        assert_eq!(find("BRRRIIING!!", false, "es").unwrap(), "¡RING!");
        assert_eq!(find("SCRUB", true, "vi").unwrap(), "CỌ CỌ");
        assert_eq!(find("Ba-dump", false, "de").unwrap(), "POCH POCH");
        assert_eq!(find("Woof, woof!", false, "it").unwrap(), "BAU BAU!");
        // Talk stays talk.
        for talk in ["Scrub.", "Clap for him!", "Knock it off!", "No!", "..."] {
            assert_eq!(find(talk, false, "vi"), None, "{talk}");
        }
    }

    #[test]
    fn the_list_is_complete() {
        assert!(language::ALL.iter().all(|l| CODES.contains(&l.code)));
        for (english, _, _) in SOUNDS {
            let mut plain: Vec<char> = english.chars().collect();
            plain.dedup();
            assert_eq!(plain.into_iter().collect::<String>(), english);
        }
    }

    #[test]
    fn a_sound_with_one_letter_wrong_is_known() {
        assert_eq!(["KTOCK", "NOCK", "RNOCK", "KNOCK", "bang"].map(nearest), [Some("knock"), Some("knock"), Some("knock"), Some("knock"), Some("bang")]);
        assert_eq!(["TOP", "FREEZE", "KN", "BLOCKS", "SHOCKED"].map(nearest), [None; 5]);
    }
}
