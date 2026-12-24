//! Sign-in auto-start:
//! - Windows: HKCU\Software\Microsoft\Windows\CurrentVersion\Run
//! - Linux: ~/.config/autostart/grim.desktop (Mint XFCE, Ubuntu, Fedora)

use anyhow::{bail, Context, Result};
#[cfg(windows)]
use std::process::Command;

#[cfg(windows)]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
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

#[cfg(target_os = "linux")]
fn autostart_desktop_path() -> Result<std::path::PathBuf> {
    let base = if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        std::path::PathBuf::from(xdg)
    } else if let Some(home) = std::env::var_os("HOME") {
        std::path::PathBuf::from(home).join(".config")
    } else {
        bail!("neither XDG_CONFIG_HOME nor HOME is set");
    };
    Ok(base.join("autostart").join("grim.desktop"))
}

/// Registers or removes Grim from the current user's desktop session autostart.
pub fn sync(enabled: bool, config_path: &std::path::Path) -> Result<()> {
    #[cfg(windows)]
    {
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
                let lower = err.to_ascii_lowercase();
                if !lower.contains("unable to find") {
                    bail!("reg delete failed: {}", err.trim());
                }
            }
        }
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let desktop = autostart_desktop_path()?;
        if enabled {
            if let Some(dir) = desktop.parent() {
                std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            }
            let exe = std::env::current_exe().context("resolving current executable path")?;
            let abs_cfg = std::path::absolute(config_path).unwrap_or_else(|_| config_path.to_path_buf());
            let content = format!(
                "[Desktop Entry]\nType=Application\nName=Grim\nComment=Low-memory dictation tray app\nExec=\"{}\" --config \"{}\"\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                exe.display(),
                abs_cfg.display()
            );
            std::fs::write(&desktop, content)
                .with_context(|| format!("writing {}", desktop.display()))?;
        } else if desktop.exists() {
            std::fs::remove_file(&desktop)
                .with_context(|| format!("removing {}", desktop.display()))?;
        }
        return Ok(());
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (enabled, config_path);
        bail!("autostart is only supported on Windows and Linux")
    }
}
