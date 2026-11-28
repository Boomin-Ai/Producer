use anyhow::{ensure, Result};
use std::{ffi::OsStr, path::Path};

#[cfg(unix)]
pub const CURL: &str = "/usr/bin/curl";
#[cfg(windows)]
pub const CURL: &str = "curl.exe";

#[cfg(target_os = "macos")]
pub fn open_text(path: &Path) -> Result<()> {
    ensure!(
        std::process::Command::new("/usr/bin/open")
            .arg("-t")
            .arg(path)
            .status()?
            .success(),
        "Could not open the text file"
    );
    Ok(())
}

#[cfg(windows)]
pub fn open_text(path: &Path) -> Result<()> {
    std::process::Command::new("notepad.exe")
        .arg(path)
        .spawn()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    ensure!(
        std::process::Command::new("/usr/bin/open")
            .arg(target)
            .status()?
            .success(),
        "Could not open the item"
    );
    Ok(())
}

#[cfg(windows)]
pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{w, PCWSTR},
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let encoded: Vec<_> = target.as_ref().encode_wide().chain([0]).collect();
    ensure!(
        encoded[..encoded.len() - 1].iter().all(|&c| c != 0),
        "Invalid path or URL"
    );
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(encoded.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(result.0 as isize > 32, "Windows could not open the item");
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn reveal(path: &Path) -> Result<()> {
    ensure!(
        std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .status()?
            .success(),
        "Could not open the folder"
    );
    Ok(())
}

#[cfg(windows)]
pub fn reveal(path: &Path) -> Result<()> {
    open(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("File has no containing folder"))?,
    )
}

#[cfg(target_os = "linux")]
pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    ensure!(std::process::Command::new("xdg-open").arg(target).status()?.success(), "Failed to open item");
    Ok(())
}
#[cfg(target_os = "linux")]
pub fn open_text(path: &Path) -> Result<()> { open(path) }
#[cfg(target_os = "linux")]
pub fn reveal(path: &Path) -> Result<()> { open(path.parent().unwrap_or(path)) }
