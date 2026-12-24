//! Optional cloud transcription & text polish: POSTs to OpenAI-compatible endpoints with
//! `curl.exe` (shipped with Windows), so no HTTP stack is added to the binary. The API key is
//! passed through curl's stdin config, never the command line.

use anyhow::{bail, Context, Result};
use std::io::Write;
use std::path::Path;

use crate::config::CloudConfig;

fn hide_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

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

    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    hide_window(&mut cmd);
    let mut child = cmd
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

/// Optional cloud LLM pass over already-transcribed text (never audio) for grammar/homophone
/// cleanup or explicit spoken rewrite instructions.
pub fn polish_text(
    text: &str,
    instruction: Option<&str>,
    profile_name: &str,
    style_hint: Option<&str>,
    cfg: &CloudConfig,
) -> Result<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let style_clause = style_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| format!(" Preferred writing style for this app: {s}."))
        .unwrap_or_default();
    let system = match instruction {
        Some(inst) => format!(
            "Transform the user's text according to this instruction: {inst}. Context: active app category is {profile_name}.{style_clause} Preserve URLs and code identifiers verbatim. Return ONLY the final text with no quotes, markdown fences, or preamble."
        ),
        None => format!(
            "Clean up this speech-to-text transcript for an app in the {profile_name} category:{style_clause} Fix obvious homophones, punctuation, capitalization, and broken clauses while preserving the speaker's exact wording, language, URLs, and code identifiers. Do NOT answer questions or add commentary. Return ONLY the cleaned text."
        ),
    };
    let out = chat_completion(&system, trimmed, cfg, "15")?;
    if out.is_empty() {
        Ok(trimmed.to_string())
    } else {
        Ok(out)
    }
}

/// Summarizes a completed meeting note into Markdown bullet points and action items.
pub fn summarize_meeting(transcript: &str, cfg: &CloudConfig) -> Result<String> {
    let trimmed = transcript.trim();
    if trimmed.is_empty() {
        bail!("meeting transcript is empty");
    }
    // Keep the request bounded within standard chat context windows.
    let mut slice = trimmed;
    const MAX_BYTES: usize = 24_000;
    if slice.len() > MAX_BYTES {
        let mut start = slice.len() - MAX_BYTES;
        while !slice.is_char_boundary(start) {
            start += 1;
        }
        slice = &slice[start..];
    }
    let system = "Summarize this meeting transcript cleanly in Markdown using two headings: '### Summary' (3-5 concise bullets) and '### Action Items' (checkbox bullets, or '- None noted.'). Preserve names, numbers, and concrete decisions.";
    chat_completion(system, slice, cfg, "45")
}

fn chat_completion(system: &str, user: &str, cfg: &CloudConfig, timeout_secs: &str) -> Result<String> {
    let url = cfg.chat_url.trim();
    if url.is_empty() {
        bail!("[cloud] chat_url is empty");
    }
    let model = cfg.chat_model.trim();
    if model.is_empty() {
        bail!("[cloud] chat_model is empty");
    }
    let key = cfg.api_key.trim();
    if key.is_empty() {
        bail!("[cloud] api_key is empty");
    }

    let payload = serde_json::json!({
        "model": model,
        "temperature": 0.1,
        "messages": [
            { "role": "system", "content": system },
            { "role": "user", "content": user }
        ]
    });

    let body_path = std::env::temp_dir().join(format!("grim-chat-{}.json", std::process::id()));
    std::fs::write(&body_path, serde_json::to_vec(&payload)?)
        .with_context(|| format!("writing {}", body_path.display()))?;
    let res = post_json(url, &body_path, key, timeout_secs);
    let _ = std::fs::remove_file(&body_path);
    let body = res?;

    let v: serde_json::Value =
        serde_json::from_str(&body).context("cloud chat provider returned invalid JSON")?;
    let content = v
        .get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|t| t.as_str())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    Ok(content)
}

fn post_json(url: &str, body_path: &Path, api_key: &str, timeout_secs: &str) -> Result<String> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-sS",
        "--fail-with-body",
        "--max-time",
        timeout_secs,
        "-K",
        "-",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
        "--data-binary",
    ])
    .arg(format!("@{}", body_path.display()))
    .arg(url);

    cmd.stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    hide_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .context("starting curl (is it on PATH?)")?;

    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "header = \"Authorization: Bearer {}\"", api_key)
            .context("writing curl config")?;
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
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
