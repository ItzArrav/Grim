//! Windows sign-in auto-start via HKCU\Software\Microsoft\Windows\CurrentVersion\Run.

use anyhow::{bail, Context, Result};
use std::process::Command;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "Grim";

#[cfg(windows)]
fn run_reg(args: &[&str]) -> Result<std::process::Output> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new("reg.exe")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("running reg.exe")
}

#[cfg(not(windows))]
fn run_reg(_args: &[&str]) -> Result<std::process::Output> {
    bail!("autostart is only supported on Windows")
}

/// Registers or removes Grim in the current user's Windows startup Run key.
pub fn sync(enabled: bool, config_path: &std::path::Path) -> Result<()> {
    if enabled {
        let exe = std::env::current_exe().context("resolving current executable path")?;
        let abs_cfg = std::path::absolute(config_path).unwrap_or_else(|_| config_path.to_path_buf());
        let cmd = format!("\"{}\" --config \"{}\"", exe.display(), abs_cfg.display());
        let out = run_reg(&[
            "add",
            RUN_KEY,
            "/v",
            VALUE_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &cmd,
            "/f",
        ])?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            bail!("reg add failed: {}", err.trim());
        }
    } else {
        let out = run_reg(&["delete", RUN_KEY, "/v", VALUE_NAME, "/f"])?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            // Ignore "unable to find the specified registry key or value" when already absent.
            let lower = err.to_ascii_lowercase();
            if !lower.contains("unable to find") {
                bail!("reg delete failed: {}", err.trim());
            }
        }
    }
    Ok(())
}
