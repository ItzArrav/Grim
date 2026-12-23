//! Optional cloud transcription: POSTs a 16 kHz mono WAV to an OpenAI-compatible
//! `/audio/transcriptions` endpoint with `curl.exe` (shipped with Windows), so no HTTP stack is
//! added to the binary. The API key is passed through curl's stdin config, never the command line.

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;

use crate::config::CloudConfig;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Uploads `audio_16k` and returns `(text, language)` (language may be empty).
pub fn transcribe(audio_16k: &[f32], cfg: &CloudConfig, language: &str) -> Result<(String, String)> {
    let path = std::env::temp_dir().join(format!("grim-cloud-{}.wav", std::process::id()));
    write_wav(&path, audio_16k)?;
    let result = request(&path, cfg, language);
    let _ = std::fs::remove_file(&path);
    result
}

fn write_wav(path: &Path, audio: &[f32]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: crate::audio::TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .with_context(|| format!("creating {}", path.display()))?;
    for &s in audio {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    w.finalize()?;
    Ok(())
}

fn request(path: &Path, cfg: &CloudConfig, language: &str) -> Result<(String, String)> {
    let url = cfg.url.trim();
    if url.is_empty() {
        bail!("[cloud] url is empty");
    }
    if cfg.model.trim().is_empty() {
        bail!("[cloud] model is empty");
    }

    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "--fail-with-body", "--max-time", "180", "-K", "-", "-X", "POST"])
        .arg(url)
        .arg("-F")
        .arg(format!("file=@{};type=audio/wav", path.display()))
        .arg("-F")
        .arg(format!("model={}", cfg.model.trim()));
    let lang = language.trim();
    if !lang.is_empty() && !lang.eq_ignore_ascii_case("auto") {
        cmd.arg("-F").arg(format!("language={lang}"));
    }

    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .context("starting curl (is it on PATH?)")?;

    if !cfg.api_key.trim().is_empty() {
        if let Some(mut stdin) = child.stdin.take() {
            writeln!(stdin, "header = \"Authorization: Bearer {}\"", cfg.api_key.trim())
                .context("writing curl config")?;
        }
    }

    let out = child.wait_with_output().context("waiting for curl")?;
    if !out.status.success() {
        let body = String::from_utf8_lossy(&out.stdout);
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = if !err.trim().is_empty() {
            err.trim().to_string()
        } else if !body.trim().is_empty() {
            body.trim().to_string()
        } else {
            format!("curl exited with {}", out.status)
        };
        bail!("{msg}");
    }

    let body = String::from_utf8_lossy(&out.stdout);
    let v: serde_json::Value =
        serde_json::from_str(&body).context("cloud provider returned invalid JSON")?;
    let text = v
        .get("text")
        .and_then(|t| t.as_str())
        .unwrap_or_default()
        .to_string();
    let lang = v
        .get("language")
        .and_then(|t| t.as_str())
        .unwrap_or_default()
        .to_string();
    Ok((text, lang))
}
