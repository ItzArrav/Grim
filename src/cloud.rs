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

fn validate_cloud_url(url: &str) -> Result<&str> {
    let u = url.trim();
    if u.is_empty() {
        bail!("[cloud] endpoint URL is empty");
    }
    if u.chars().any(char::is_control) {
        bail!("[cloud] endpoint URL contains control characters");
    }
    let is_https = u.starts_with("https://");
    let is_local_http = u.starts_with("http://127.0.0.1:")
        || u.starts_with("http://127.0.0.1/")
        || u.starts_with("http://localhost:")
        || u.starts_with("http://localhost/");
    if !is_https && !is_local_http {
        bail!("[cloud] endpoint URL must use https://");
    }
    Ok(u)
}

fn validate_api_key(key: &str) -> Result<&str> {
    let k = key.trim();
    if k.chars().any(|c| c == '"' || c == '\\' || c.is_control()) {
        bail!("[cloud] api_key contains invalid characters");
    }
    Ok(k)
}

/// Uploads `audio_16k` and returns `(text, language)` (language may be empty).
pub fn transcribe(audio_16k: &[f32], cfg: &CloudConfig, language: &str) -> Result<(String, String)> {
    let (file, path) = crate::asr::create_private_temp_file("grim-cloud", "wav")?;
    drop(file);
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
    let url = validate_cloud_url(&cfg.url)?;
    let api_key = validate_api_key(&cfg.api_key)?;
    if cfg.model.trim().is_empty() {
        bail!("[cloud] model is empty");
    }

    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-sS", "--fail-with-body", "--max-time", "180", "-K", "-", "-X", "POST"]);
    if url.starts_with("https://") {
        cmd.args(["--proto", "=https", "--proto-redir", "=https"]);
    }
    cmd.arg(url)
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

    if !api_key.is_empty() {
        if let Some(mut stdin) = child.stdin.take() {
            writeln!(stdin, "header = \"Authorization: Bearer {}\"", api_key)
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
    let url = validate_cloud_url(&cfg.chat_url)?;
    let model = cfg.chat_model.trim();
    if model.is_empty() {
        bail!("[cloud] chat_model is empty");
    }
    let key = validate_api_key(&cfg.api_key)?;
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

    let (mut f, body_path) = crate::asr::create_private_temp_file("grim-chat", "json")?;
    f.write_all(&serde_json::to_vec(&payload)?)
        .with_context(|| format!("writing {}", body_path.display()))?;
    drop(f);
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
    ]);
    if url.starts_with("https://") {
        cmd.args(["--proto", "=https", "--proto-redir", "=https"]);
    }
    cmd.arg(format!("@{}", body_path.display()))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_insecure_urls_and_injected_api_keys() {
        assert!(validate_cloud_url("https://api.groq.com/v1").is_ok());
        assert!(validate_cloud_url("http://127.0.0.1:8080/v1").is_ok());
        assert!(validate_cloud_url("http://evil.example.com/v1").is_err());
        assert!(validate_cloud_url("https://api.groq.com/v1\nurl = evil").is_err());

        assert!(validate_api_key("gsk_test_123456").is_ok());
        assert!(validate_api_key("gsk_bad\"\nurl = evil").is_err());
        assert!(validate_api_key("gsk_bad\\escape").is_err());
    }
}
