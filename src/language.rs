//! The languages that pages can be translated into.
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Language {
    pub code: &'static str,
    /// Its name in English, for the model.
    pub name: &'static str,
    /// Its own name, for the list in the window.
    pub own: &'static str,
    /// For reading pages that are already in this language.
    #[serde(skip)]
    pub read: &'static str,
    /// What makes a line sound natural.
    #[serde(skip)]
    pub advice: &'static str,
    /// How people talk to each other when the user has not said anything about it.
    #[serde(skip)]
    pub usual: &'static str,
    /// Examples for the window.
    pub notes: &'static str,
    pub people: &'static str,
    pub line: &'static str,
}

pub static ALL: [Language; 7] = [
    Language {
        code: "vi", name: "Vietnamese", own: "Tiếng Việt", read: "vi-VT",
        advice: "Use particles such as đấy, nhé, mà, à, hả where natural. Never use 'bạn' for 'you'.",
        usual: "friends and classmates call each other tớ/cậu.",
        notes: "two classmates, tớ/cậu. The teacher says thầy/em.",
        people: "Saito, a young doctor, to the old director: cháu/bác\nSaito to his friend: tớ/cậu",
        line: "Are you okay? = Có sao không?",
    },
    Language {
        code: "id", name: "Indonesian", own: "Bahasa Indonesia", read: "id-ID",
        advice: "Use relaxed everyday Indonesian, with particles such as sih, dong, kok, deh where natural. Never use 'Anda' among friends. 'Ladies and gentlemen' is 'Hadirin sekalian'.",
        usual: "friends and classmates call each other aku/kamu.",
        notes: "two close friends, gue/lo. The teacher says Bapak.",
        people: "Saito, a young doctor, to the old director: saya/Bapak\nSaito to his friend: gue/lo",
        line: "Are you okay? = Kamu nggak apa-apa?",
    },
    Language {
        code: "es", name: "Spanish", own: "Español", read: "es-ES",
        advice: "Use natural spoken Spanish that readers in every country understand. Open questions with ¿ and exclamations with ¡.",
        usual: "friends and classmates call each other tú, and a group is ustedes.",
        notes: "two classmates, tú. They call the king usted.",
        people: "Saito, a young doctor, to the old director: usted\nSaito to his friend: tú",
        line: "Are you okay? = ¿Estás bien?",
    },
    Language {
        code: "pt", name: "Brazilian Portuguese", own: "Português (Brasil)", read: "pt-BR",
        advice: "Use natural spoken Brazilian Portuguese, with words such as né, tá, a gente where natural.",
        usual: "friends and classmates call each other você.",
        notes: "two classmates, você. They call the king Vossa Majestade.",
        people: "Saito, a young doctor, to the old director: o senhor\nSaito to his friend: você",
        line: "Are you okay? = Você tá bem?",
    },
    Language {
        code: "fr", name: "French", own: "Français", read: "fr-FR",
        advice: "Use natural spoken French, with 'on' for 'we' where natural.",
        usual: "friends and classmates call each other tu.",
        notes: "two classmates, tu. They say vous to the teacher.",
        people: "Saito, a young doctor, to the old director: vous\nSaito to his friend: tu",
        line: "Are you okay? = Ça va ?",
    },
    Language {
        code: "de", name: "German", own: "Deutsch", read: "de-DE",
        advice: "Use natural spoken German, with particles such as doch, mal, ja, denn where natural.",
        usual: "friends and classmates call each other du.",
        notes: "two classmates, du. They say Sie to the teacher.",
        people: "Saito, a young doctor, to the old director: Sie\nSaito to his friend: du",
        line: "Are you okay? = Alles okay?",
    },
    Language {
        code: "it", name: "Italian", own: "Italiano", read: "it-IT",
        advice: "Use natural spoken Italian, with words such as dai, mica, ma where natural.",
        usual: "friends and classmates call each other tu.",
        notes: "two classmates, tu. They say Lei to the teacher.",
        people: "Saito, a young doctor, to the old director: Lei\nSaito to his friend: tu",
        line: "Are you okay? = Tutto bene?",
    },
];

/// Vietnamese came first, so it is also what an unknown code means.
pub fn find(code: &str) -> &'static Language {
    ALL.iter().find(|l| l.code == code).unwrap_or(&ALL[0])
}

impl Language {
    /// Each language has its own results. Vietnamese keeps the folder it always had.
    pub fn ending(&self) -> String {
        if self.code == "vi" { "-translate".into() } else { format!("-translate-{}", self.code) }
    }
}
