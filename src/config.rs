use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub autostart: bool,
    /// Show the compact floating bottom pill + ambient edge glow while listening/transcribing.
    pub overlay: bool,
    pub hotkey: HotkeyConfig,
    pub model: ModelConfig,
    pub cloud: CloudConfig,
    pub output: OutputConfig,
    pub audio: AudioConfig,
    pub text: TextConfig,
    pub server: ServerConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            autostart: false,
            overlay: true,
            hotkey: HotkeyConfig::default(),
            model: ModelConfig::default(),
            cloud: CloudConfig::default(),
            output: OutputConfig::default(),
            audio: AudioConfig::default(),
            text: TextConfig::default(),
            server: ServerConfig::default(),
        }
    }
}

/// Optional local loopback HTTP API for scripts and AI coding agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Port on `127.0.0.1` (`0` = disabled; overrideable via `--serve <port>`).
    pub port: u16,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self { port: 7865 }
    }
}

/// Where transcription runs. Local is the default: nothing leaves the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    Local,
    FastLocal,
    Cloud,
}

/// Optional cloud transcription engine: any OpenAI-compatible `/audio/transcriptions`
/// endpoint (Groq, OpenAI, faster-whisper servers, ...). The audio is uploaded per clip,
/// so this trades privacy/offline use for much better accuracy on weak CPUs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CloudConfig {
    pub url: String,
    pub model: String,
    pub api_key: String,
    /// OpenAI-compatible `/chat/completions` endpoint used when `text.ai_polish` is enabled.
    pub chat_url: String,
    /// Chat model for optional text polish, rewrites, and meeting summaries.
    pub chat_model: String,
}

impl Default for CloudConfig {
    fn default() -> Self {
        Self {
            url: "https://api.groq.com/openai/v1/audio/transcriptions".into(),
            model: "whisper-large-v3-turbo".into(),
            api_key: String::new(),
            chat_url: "https://api.groq.com/openai/v1/chat/completions".into(),
            chat_model: "llama-3.3-70b-versatile".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeyConfig {
    /// "copilot" (Win+Shift+F23), "right_ctrl", "capslock", "f13".."f24", "pause",
    /// or any combo like "ctrl+alt+space".
    pub trigger: String,
    /// "push_to_talk" (hold to talk) or "toggle" (press to start, press again to stop).
    pub mode: ActivationMode,
    /// Global shortcut that opens the Paste Last history picker (empty = disabled).
    pub paste_last: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            trigger: "copilot".into(),
            mode: ActivationMode::PushToTalk,
            paste_last: "ctrl+alt+v".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivationMode {
    PushToTalk,
    Toggle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelConfig {
    /// "local" (transcribe.cpp offline/streaming on this machine) or "cloud" (OpenAI-compatible endpoint, see [cloud]).
    pub engine: Engine,
    /// Path to a local GGUF/ggml speech model. Relative paths are resolved against the config file's folder.
    pub path: String,
    /// "auto", "en" or "hi". "auto" lets multilingual models detect the language per clip.
    pub language: String,
    /// CPU worker threads for offline models (Vulkan GPU automatically pins threads = 1).
    pub threads: usize,
    /// Unload the model after this many minutes without dictation. 0 = keep it resident.
    pub unload_after_minutes: u64,
    /// whisper.cpp flash attention: ~25% less RAM but measurably slower on CPU (measured ~1.8x on Ryzen 7735HS).
    pub flash_attn: bool,
    /// Use the GPU (Vulkan build) when one is available. Falls back to the CPU automatically.
    pub use_gpu: bool,
    /// 1 = greedy (fastest). >1 = beam search, more accurate but slower (5 is a good accuracy try).
    pub beam_size: usize,
    /// Optional external CLI command for `engine = "fast_local"` (e.g. `sherpa-onnx-offline ... {wav}`).
    /// Leave empty to use built-in fast greedy decoding (`beam_size = 1`).
    pub fast_cmd: String,
}

impl Default for ModelConfig {
    fn default() -> Self {
        Self {
            engine: Engine::Local,
            path: "models/parakeet-unified-en-0.6b-Q8_0.gguf".into(),
            language: "auto".into(),
            threads: 4,
            unload_after_minutes: 0,
            flash_attn: false,
            use_gpu: true,
            // Beam search (5) protects accuracy and resists repetition loops; pause-based chunking
            // keeps post-release latency ~1-2 s even on long dictations.
            beam_size: 5,
            fast_cmd: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OutputConfig {
    /// "paste" (clipboard + Ctrl+V) or "type" (SendInput unicode keystrokes).
    pub method: OutputMethod,
    /// Put the previous clipboard text back after pasting.
    pub restore_clipboard: bool,
}

impl Default for OutputConfig {
    fn default() -> Self {
        Self {
            method: OutputMethod::Paste,
            restore_clipboard: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputMethod {
    Paste,
    Type,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AudioConfig {
    /// Input device name substring; empty = system default microphone.
    pub device: String,
    /// Hard cap on one recording, in seconds.
    pub max_seconds: u32,
    /// If set, every recording is also written here as a 16 kHz WAV (for benchmarks / regression clips).
    pub wav_dir: String,
    /// Play a subtle soft chime when dictation starts and stops.
    pub sound_cue: bool,
    /// Boost quiet whispered audio (lowers silence gate and applies bounded gain normalization).
    pub whisper_mode: bool,
    /// Pure-Rust RNNoise denoiser before transcription (off by default; enable for noisy mics).
    pub denoise: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device: String::new(),
            max_seconds: 120,
            wav_dir: String::new(),
            sound_cue: true,
            whisper_mode: false,
            denoise: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TextConfig {
    /// Prompt fed to whisper before each clip. Leave empty for "auto" language:
    /// an English prompt biases whisper to translate Hindi into English.
    pub initial_prompt: String,
    /// Literal find/replace pairs applied after transcription, in order.
    pub replacements: Vec<(String, String)>,
    /// Custom vocabulary words/names/jargon fed into Whisper's prompt bias.
    pub dictionary: Vec<String>,
    /// Spoken trigger -> expansion snippets (e.g. "my email" -> "me@example.com").
    pub snippets: Vec<(String, String)>,
    /// Drop hesitation sounds ("um", "uh", "hmm", ...) from the transcript.
    pub remove_fillers: bool,
    /// Extra whole words to treat as fillers (on top of the built-in English + Hindi list).
    pub fillers: Vec<String>,
    /// Detect trailing voice commands ("enter", "send", "send after 30 seconds", ...).
    pub voice_commands: bool,
    /// Adapt trailing punctuation to the focused app (Terminal, Chat, Browser, Docs).
    pub context_aware: bool,
    /// Optional cloud LLM pass for grammar polish, "rewrite ..." voice commands, and meeting summaries.
    pub ai_polish: bool,
    /// Per-app writing styles: (app or profile name, tone/style instructions e.g. "casual, lowercase").
    pub styles: Vec<(String, String)>,
    /// Bias Whisper to transcribe Hindi/Hinglish in Latin script instead of Devanagari.
    pub hinglish_latin: bool,
    /// Extra project folders whose filenames bias Whisper when coding in an IDE.
    pub workspace_dirs: Vec<String>,
}

impl Default for TextConfig {
    fn default() -> Self {
        Self {
            initial_prompt: String::new(),
            replacements: Vec::new(),
            dictionary: Vec::new(),
            snippets: Vec::new(),
            remove_fillers: true,
            fillers: Vec::new(),
            voice_commands: true,
            context_aware: true,
            ai_polish: false,
            styles: Vec::new(),
            hinglish_latin: false,
            workspace_dirs: Vec::new(),
        }
    }
}

impl Config {
    /// Where grim.toml lives when `--config` is not given.
    ///
    /// `grim.toml` in the current directory wins (backwards compatible with running from a
    /// terminal in the project folder), then next to the executable (portable app), and finally
    /// `%APPDATA%\Grim` when the exe folder is read-only (e.g. Program Files). This avoids the
    /// "Access is denied" crash when the process starts in a read-only folder like system32.
    pub fn default_path() -> PathBuf {
        let cwd_cfg = PathBuf::from("grim.toml");
        if cwd_cfg.exists() {
            return cwd_cfg;
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let p = dir.join("grim.toml");
                if p.exists() {
                    return p;
                }
                let probe = dir.join(".grim-write-test");
                if std::fs::write(&probe, b"").is_ok() {
                    let _ = std::fs::remove_file(&probe);
                    return p;
                }
            }
        }
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let dir = PathBuf::from(appdata).join("Grim");
            let _ = std::fs::create_dir_all(&dir);
            return dir.join("grim.toml");
        }
        cwd_cfg
    }

    /// Loads `path`, creating it with defaults if it does not exist yet.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            let default = Config::default();
            let text = toml::to_string_pretty(&default).context("serializing default config")?;
            std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
            println!("created default config at {}", path.display());
            return Ok(default);
        }
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    /// Writes the config back to `path` (atomic replace, so a crash never leaves a half-written file).
    pub fn save(&self, path: &Path) -> Result<()> {
        let text = toml::to_string_pretty(self).context("serializing config")?;
        if let Some(dir) = path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            }
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
        std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
        Ok(())
    }

    /// Resolves the model path relative to the folder containing the config file.
    pub fn model_path(&self, config_path: &Path) -> PathBuf {
        let p = Path::new(&self.model.path);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            config_path
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .join(p)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_roundtrip() {
        let cfg = Config::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.hotkey.trigger, "copilot");
        assert!(matches!(back.hotkey.mode, ActivationMode::PushToTalk));
        assert!(matches!(back.output.method, OutputMethod::Paste));
        assert!(back.text.remove_fillers);
        assert!(back.text.fillers.is_empty());
        assert!(back.text.voice_commands);
        assert!(back.text.context_aware);
        assert!(back.text.dictionary.is_empty());
        assert!(back.text.snippets.is_empty());
        assert!(!back.text.ai_polish);
        assert_eq!(back.cloud.chat_model, "llama-3.3-70b-versatile");
        assert!(!back.autostart);
        assert!(back.overlay);
        assert!(back.audio.sound_cue);
        assert!(!back.audio.whisper_mode);
        assert!(!back.audio.denoise);
        assert!(back.text.styles.is_empty());
        assert!(!back.text.hinglish_latin);
        assert_eq!(back.hotkey.paste_last, "ctrl+alt+v");
        assert_eq!(back.server.port, 7865);
        assert_eq!(back.model.path, "models/parakeet-unified-en-0.6b-Q8_0.gguf");
    }

    #[test]
    fn partial_config_fills_defaults() {
        let cfg: Config = toml::from_str("[hotkey]\nmode = \"toggle\"\n").unwrap();
        assert_eq!(cfg.hotkey.trigger, "copilot");
        assert!(matches!(cfg.hotkey.mode, ActivationMode::Toggle));
        assert_eq!(cfg.model.threads, 4);
    }
}
