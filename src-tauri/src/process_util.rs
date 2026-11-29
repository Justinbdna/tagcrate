//! Utilitaires de lancement de sous-processus sans fenêtre console sous Windows.
//!
//! Sous Windows, tout appel à un binaire CLI (`ffmpeg`, `ffprobe`, `yt-dlp`, etc.)
//! depuis une application GUI Tauri fait brièvement clignoter une fenêtre `cmd.exe`
//! noire si le flag Win32 `CREATE_NO_WINDOW` (`0x0800_0000`) n'est pas appliqué.

use std::ffi::OsStr;

/// Flag Win32 `CREATE_NO_WINDOW` empêchant la création d'une console enfant.
#[cfg(target_os = "windows")]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Crée un `std::process::Command` configuré avec `CREATE_NO_WINDOW` sous Windows.
pub fn std_command<S: AsRef<OsStr>>(program: S) -> std::process::Command {
    let mut cmd = std::process::Command::new(program);
    configure_std_command(&mut cmd);
    cmd
}

/// Applique `CREATE_NO_WINDOW` sur un `std::process::Command` existant sous Windows.
#[cfg(target_os = "windows")]
pub fn configure_std_command(cmd: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// No-op sur macOS / Linux.
#[cfg(not(target_os = "windows"))]
pub fn configure_std_command(cmd: &mut std::process::Command) -> &mut std::process::Command {
    cmd
}

/// Crée un `tokio::process::Command` configuré avec `CREATE_NO_WINDOW` sous Windows.
pub fn tokio_command<S: AsRef<OsStr>>(program: S) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(program);
    configure_tokio_command(&mut cmd);
    cmd
}

/// Applique `CREATE_NO_WINDOW` sur un `tokio::process::Command` existant sous Windows.
#[cfg(target_os = "windows")]
pub fn configure_tokio_command(
    cmd: &mut tokio::process::Command,
) -> &mut tokio::process::Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
}

/// No-op sur macOS / Linux.
#[cfg(not(target_os = "windows"))]
pub fn configure_tokio_command(
    cmd: &mut tokio::process::Command,
) -> &mut tokio::process::Command {
    cmd
}
