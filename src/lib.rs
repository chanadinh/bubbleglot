//! Translates English comic pages into Vietnamese on this computer.
pub mod flux;
pub mod folder;
pub mod learn;
pub mod letter;
pub mod model;
pub mod ocr;
pub mod page;
pub mod repair;
pub mod tools;
pub mod update;

use std::path::PathBuf;

/// Where settings and learned lines live.
pub fn data_dir() -> PathBuf {
    match std::env::var_os("MANGA_DATA") {
        Some(dir) => PathBuf::from(dir),
        None => dirs::data_dir().unwrap_or_else(|| PathBuf::from(".")).join("Manga Translator"),
    }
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
