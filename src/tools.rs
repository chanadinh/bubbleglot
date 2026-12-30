//! Runs other programs and checks files.
use anyhow::{Result, bail};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// A program that comes with the system, without a console window on Windows.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

pub fn system(name: &str) -> PathBuf {
    match std::env::var_os("SystemRoot") {
        Some(windows) if cfg!(windows) => Path::new(&windows).join("System32").join(format!("{name}.exe")),
        _ => Path::new("/usr/bin").join(name),
    }
}

/// Waits for a program, and ends it when the user presses Stop.
pub fn wait(mut child: Child, stop: &AtomicBool, mut each: impl FnMut()) -> Result<bool> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if stop.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("stopped");
        }
        each();
        std::thread::sleep(Duration::from_millis(200));
    }
}

pub fn checksum(file: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    let mut file = std::fs::File::open(file)?;
    let mut piece = vec![0; 1 << 20];
    loop {
        match file.read(&mut piece)? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => hash.update(&piece[..n]),
        }
    }
}

pub fn length(file: &Path) -> u64 {
    file.metadata().map_or(0, |m| m.len())
}
