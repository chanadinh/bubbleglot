//! Translates English comic pages into other languages on this computer.
mod burst;
pub mod flux;
pub mod folder;
pub mod language;
pub mod lasso;
pub mod learn;
pub mod letter;
pub mod model;
pub mod ocr;
pub mod page;
pub mod repair;
mod sounds;
pub mod story;
pub mod tools;
pub mod update;

use std::path::PathBuf;

/// Where settings and learned lines live.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("MANGA_DATA") {
        Some(dir) => PathBuf::from(dir),
        None => {
            let all = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
            renamed(&all.join("Manga Translator"), all.join("BubbleGlot"))
        }
    }
}

/// Brings settings, learned lines and FLUX along from the time when the app had another name.
fn renamed(old: &std::path::Path, new: PathBuf) -> PathBuf {
    if !new.exists() && old.exists() && std::fs::rename(old, &new).is_err() {
        return old.into();
    }
    new
}

/// Writes a file in one step, so a crash never leaves half of it behind.
pub fn save(path: &std::path::Path, bytes: &[u8]) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let partial = path.with_file_name(format!(".{name}.part"));
    std::fs::write(&partial, bytes)?;
    std::fs::rename(&partial, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_moves_to_the_new_name_once() {
        let dir = std::env::temp_dir().join(format!("manga-test-{}-renamed", std::process::id()));
        let (old, new) = (dir.join("old"), dir.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("settings.json"), "kept").unwrap();
        assert_eq!(renamed(&old, new.clone()), new);
        assert_eq!(std::fs::read_to_string(new.join("settings.json")).unwrap(), "kept");
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(renamed(&old, new.clone()), new);
        assert!(old.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
