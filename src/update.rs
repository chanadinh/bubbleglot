//! Keeps the app up to date from its GitHub releases. A new version is downloaded and
//! checked while the app is open, and takes its place when the app closes.
use crate::tools::{checksum, command, system};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const PROJECT: &str = "chanadinh/manga-translator";
const FILE: &str = if cfg!(windows) { "Manga-Translator-Setup.exe" } else { "Manga-Translator-Mac.zip" };
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// A checked version that is ready to take the place of this one.
#[derive(Clone)]
pub struct Ready {
    pub version: String,
    /// The new app on the Mac, the setup program on a PC.
    new: PathBuf,
    /// The app to replace.
    old: PathBuf,
}

fn numbers(version: &str) -> Vec<u32> {
    version.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

fn folder() -> PathBuf {
    crate::data_dir().join("update")
}

/// The app as it is installed; none if it runs from a place where it can't be replaced.
fn installed() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    if cfg!(windows) {
        // Only what the setup program put there. An unzipped copy is the user's own.
        return program.with_file_name("Uninstall.exe").exists().then_some(program);
    }
    let app = program.ancestors().nth(3)?;
    let fixed = !app.starts_with("/Volumes") && !app.to_string_lossy().contains("/AppTranslocation/");
    let writable = std::fs::metadata(app.parent()?).is_ok_and(|m| !m.permissions().readonly());
    (fixed && writable && app.extension()? == "app").then(|| app.into())
}

/// GitHub's own tool. While the project is private, only its signed-in user can see the releases.
fn gh() -> Command {
    let places = ["/opt/homebrew/bin/gh", "/usr/local/bin/gh", r"C:\Program Files\GitHub CLI\gh.exe"];
    command(places.iter().map(Path::new).find(|p| p.exists()).unwrap_or(Path::new("gh")))
}

fn output(mut program: Command) -> Result<Vec<u8>> {
    let done = program.stderr(Stdio::null()).output()?;
    ensure!(done.status.success(), "no answer");
    Ok(done.stdout)
}

fn curl(address: &str) -> Command {
    let mut curl = command(system("curl"));
    curl.args(["-fsSL", "--proto", "=https", "--connect-timeout", "15", "--max-time", "900", address]);
    curl
}

/// The newest release, and whether it took `gh` to see it.
fn latest() -> Result<(Release, bool)> {
    let path = format!("repos/{PROJECT}/releases/latest");
    if let Ok(answer) = output(curl(&format!("https://api.github.com/{path}"))) {
        return Ok((serde_json::from_slice(&answer)?, false));
    }
    let mut gh = gh();
    gh.args(["api", &path]);
    let answer = output(gh).context(
        "Can't see the updates. While the project on GitHub is private, this computer needs GitHub CLI: \
         install it from cli.github.com, then run: gh auth login",
    )?;
    Ok((serde_json::from_slice(&answer)?, true))
}

/// Downloads a newer version if there is one, and checks it.
pub fn prepare() -> Result<Option<Ready>> {
    let (release, private) = latest()?;
    let version = release.tag_name.trim_start_matches('v').to_string();
    if numbers(&version) <= numbers(VERSION) {
        return Ok(None);
    }
    let Some(old) = installed() else {
        bail!("Version {version} is out. This copy can't replace itself; get the new one from github.com/{PROJECT}/releases");
    };
    let asset = release.assets.iter().find(|a| a.name == FILE).context("The new version is not ready for this system yet")?;
    let sum = asset.digest.as_deref().and_then(|d| d.strip_prefix("sha256:")).context("The new version has no checksum")?;
    let (folder, file) = (folder(), folder().join(FILE));
    std::fs::create_dir_all(&folder)?;
    if !checksum(&file).is_ok_and(|s| s == sum) {
        let mut download = if private { gh() } else { curl(&asset.browser_download_url) };
        if private {
            download.args(["release", "download", &release.tag_name, "-R", PROJECT, "-p", FILE, "--clobber", "-O"]);
        } else {
            download.arg("-o");
        }
        download.arg(&file);
        output(download).context("The download of the new version broke off")?;
        ensure!(checksum(&file)? == sum, "The new version arrived damaged");
    }
    let new = if cfg!(windows) { file } else { unpack(&file, &version)? };
    Ok(Some(Ready { version, new, old }))
}

fn unpack(file: &Path, version: &str) -> Result<PathBuf> {
    let place = folder().join("new");
    let _ = std::fs::remove_dir_all(&place);
    let mut ditto = command(system("ditto"));
    ditto.args(["-x", "-k"]).arg(file).arg(&place);
    output(ditto).context("The new version could not be unpacked")?;
    let app = place.join("Manga Translator.app");
    let mut codesign = command(system("codesign"));
    codesign.args(["--verify", "--strict"]).arg(&app);
    output(codesign).context("The new version is damaged")?;
    let info = std::fs::read_to_string(app.join("Contents/Info.plist"))?;
    ensure!(info.contains(&format!("<string>{version}</string>")), "The download is not version {version}");
    Ok(app)
}

impl Ready {
    /// Puts the new version in place. The app has to close right after this.
    pub fn install(&self, restart: bool) -> Result<()> {
        if cfg!(windows) {
            // The setup program waits until this app is closed.
            let mut setup = command(&self.new);
            setup.args(["/S", "/UPDATE"]);
            if restart {
                setup.arg("/RESTART");
            }
            setup.spawn()?;
            return Ok(());
        }
        // A copy next to the old app first, so that the switch itself is only two renames.
        let (next, last) = (self.old.with_file_name(".Manga Translator new.app"), folder().join("last.app"));
        let _ = (std::fs::remove_dir_all(&next), std::fs::remove_dir_all(&last));
        let mut ditto = command(system("ditto"));
        ditto.arg(&self.new).arg(&next);
        output(ditto).context("The new version could not be copied")?;
        std::fs::rename(&self.old, &last)?;
        if let Err(error) = std::fs::rename(&next, &self.old) {
            std::fs::rename(&last, &self.old)?;
            return Err(error.into());
        }
        let _ = std::fs::remove_dir_all(&self.new);
        if restart {
            let mut again = command("/bin/sh");
            again.args(["-c", "sleep 1; exec /usr/bin/open -n \"$0\""]).arg(&self.old).spawn()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(numbers("v2.10.0") > numbers("2.9.1"));
        assert!(numbers("v2.1.0") <= numbers("2.1.0"));
        assert!(numbers("nonsense") < numbers(VERSION));
    }

    #[test]
    fn the_switch_replaces_the_app() {
        if cfg!(windows) {
            return;
        }
        let dir = std::env::temp_dir().join(format!("manga-test-{}-update", std::process::id()));
        let (new, old) = (dir.join("new/Manga Translator.app"), dir.join("apps/Manga Translator.app"));
        for (app, text) in [(&new, "new"), (&old, "old")] {
            std::fs::create_dir_all(app).unwrap();
            std::fs::write(app.join("version"), text).unwrap();
        }
        std::fs::create_dir_all(folder()).unwrap();
        Ready { version: "9.0.0".into(), new: new.clone(), old: old.clone() }.install(false).unwrap();
        assert_eq!(std::fs::read_to_string(old.join("version")).unwrap(), "new");
        assert!(!new.exists());
        std::fs::remove_dir_all(folder().join("last.app")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
